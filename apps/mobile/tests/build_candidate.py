"""Build isolated, non-debug APKs for an offline upgrade rehearsal. Never uses a supplied key."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
from zipfile import ZipFile

MOBILE = Path(__file__).resolve().parents[1]
ANDROID = MOBILE / "src-tauri/gen/android"
UNSIGNED = ANDROID / "app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk"
TARGETS = {"arm64": "aarch64", "x64": "x86_64"}


def build(output, code):
    output.mkdir(parents=True, exist_ok=False)
    sdk = Path(os.environ["ANDROID_HOME"]) / "build-tools/36.0.0"
    java = Path(os.environ["JAVA_HOME"]) / "bin"
    signer = [java / "java", "-jar", sdk / "lib/apksigner.jar"]
    version = json.loads((MOBILE.parents[1] / "package.json").read_bytes())["version"]
    env = dict(os.environ, ORG_GRADLE_PROJECT_yeziInstall="true")
    pnpm = shutil.which("pnpm")
    if not pnpm:
        raise SystemExit("pnpm required")

    def run(*args, signing=False, cwd=MOBILE):
        subprocess.run(args, cwd=cwd, env=private if signing else env, check=True)

    with tempfile.TemporaryDirectory() as tmp:
        key = Path(tmp) / "test.p12"
        private = dict(env, YEZI_EPHEMERAL=secrets.token_hex(32))
        run(java / "keytool", "-genkeypair", "-keystore", key, "-storetype", "PKCS12",
            "-storepass:env", "YEZI_EPHEMERAL", "-keyalg", "RSA", "-keysize", "3072", "-validity", "30",
            "-alias", "test", "-dname", "CN=YeZi Local Test Only", signing=True)
        cert = subprocess.check_output([java / "keytool", "-exportcert", "-keystore", key, "-alias", "test",
                                        "-storepass:env", "YEZI_EPHEMERAL"], env=private)
        fingerprint = hashlib.sha256(cert).hexdigest()
        print("Test certificate SHA-256", fingerprint, flush=True)
        builds = [("test", code - 1), ("test", code), ("arm64", code), ("x64", code)]
        for kind, number in builds:
            targets = list(TARGETS.values()) if kind == "test" else [TARGETS[kind]]
            env["ORG_GRADLE_PROJECT_yeziTestVersionCode"] = str(number)
            abis = ["arm64-v8a" if t == "aarch64" else t for t in targets]
            if number < code:
                run(pnpm, "exec", "tauri", "android", "build", "--apk", "--target", *targets)
                with ZipFile(UNSIGNED) as archive:
                    libraries = {abi: hashlib.sha256(archive.read(f"lib/{abi}/libyezi_mobile.so")).digest()
                                 for abi in abis}
            else:
                # Package the exact same embedded frontend and Rust binaries. Gradle applies
                # only the new Android version code and the requested ABI filters.
                run(ANDROID / ("gradlew.bat" if os.name == "nt" else "gradlew"), "--offline",
                    ":app:assembleUniversalRelease", "-x", ":app:rustBuildUniversalRelease",
                    "-PabiList=" + ",".join(abis), cwd=ANDROID)
                with ZipFile(UNSIGNED) as archive:
                    for abi in abis:
                        if hashlib.sha256(archive.read(f"lib/{abi}/libyezi_mobile.so")).digest() != libraries[abi]:
                            raise SystemExit(f"Native library changed during packaging: {abi}")
            info = subprocess.check_output([sdk / "aapt2", "dump", "badging", UNSIGNED]).decode()
            if (not re.search(r"^package: name='com\.yezi\.mobile\.test' versionCode='%d' " % number, info)
                    or "application-debuggable" in info):
                raise SystemExit("Unexpected package, version or build type")
            path = output / f"{kind}-{number}.apk"
            run(sdk / "zipalign", "-c", "-P", "16", "4", UNSIGNED)
            run(*signer, "sign", "--ks", key, "--ks-pass", "env:YEZI_EPHEMERAL", "--v4-signing-enabled",
                "false", "--out", path, UNSIGNED, signing=True)
            signed = subprocess.check_output([*signer, "verify", "--verbose", "--print-certs", path], env=env)
            if fingerprint not in signed.decode().lower():
                raise SystemExit("Unexpected signer")
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            print(path, path.stat().st_size, digest, flush=True)
            previous = ["--previous", output / f"test-{code - 1}.apk"] if number == code else []
            run(sys.executable, "-B", MOBILE / "tests/check_apk.py", path, *abis, "--test-release",
                "--cert-sha256", fingerprint, "--version-code", str(number), "--version-name", version,
                "--sha256", digest, *previous)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path, help="new directory for this test pair and ABI comparison builds")
    parser.add_argument("code", type=int, help="test versionCode (also builds code - 1)")
    args = parser.parse_args()
    if not 2 <= args.code <= 2_100_000_000:
        parser.error("code must leave space for a positive predecessor")
    build(args.output.resolve(), args.code)
