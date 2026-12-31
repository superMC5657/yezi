"""Build private APK samples. Optional --classes uses the debug Kotlin output.

Run from the repository root after building the mobile debug APK:
  python apps/mobile/tests/apk_samples.py <new-dir> --classes apps/mobile/src-tauri/gen/android/app/build/tmp/kotlin-classes/universalDebug
Install only <new-dir>/reader-test.apk on a disposable emulator. Then run:
  adb shell am instrument -w org.yezi.readertest/.ReaderTest
The test application targets itself, requires no permissions and installs no samples.

For a disposable upgrade test, use --updates instead of --classes. This produces
five launchable, permission-free APKs with one display version. Build them in
one run so the compatible variants share a temporary signing key.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess
import tempfile
from zipfile import ZipFile

SDK = Path(os.environ["ANDROID_HOME"])
TOOLS = SDK / "build-tools/36.0.0"
ANDROID = SDK / "platforms/android-36/android.jar"
JAVA = Path(os.environ["JAVA_HOME"]) / "bin"
WIN = os.name == "nt"
NDK = Path(os.environ.get("NDK_HOME", SDK / "ndk/29.0.14206865"))
CLANG = NDK / "toolchains/llvm/prebuilt" / ("windows-x86_64" if WIN else "linux-x86_64") / "bin/clang"


def run(*args):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)


def reader(classes, tmp):
    gradle = Path(os.environ.get("GRADLE_USER_HOME", Path.home() / ".gradle"))
    cache = gradle / "caches/modules-2/files-2.1"
    std = next(cache.glob("org.jetbrains.kotlin/kotlin-stdlib/2.3.10/*/kotlin-stdlib-2.3.10.jar"))
    # Keep D8 aligned with the app's Kotlin metadata version.
    agp = next(cache.glob("com.android.tools.build/builder/8.13.2/*/builder-8.13.2.jar"))
    harness = Path(__file__).with_name("ReaderTest.java")
    run(JAVA / "javac", "--release", "17", "-classpath", os.pathsep.join(map(str, [classes, ANDROID, std])),
        "-d", tmp, harness)
    mobile = classes / "com/yezi/mobile"
    run(JAVA / "java", "-cp", agp, "com.android.tools.r8.D8",
        "--lib", ANDROID, "--min-api", "24", "--output", tmp,
        tmp / "org/yezi/readertest/ReaderTest.class", *mobile.glob("ApkInspectionKt*.class"),
        mobile / "Manifest.class", std)


def sample_key(key):
    run(JAVA / "keytool", "-genkeypair", "-keyalg", "RSA", "-keystore", key,
        "-storepass", "sample", "-alias", "sample", "-dname", "CN=Yezi Archive Test")
    cert = subprocess.check_output([JAVA / "keytool", "-exportcert", "-keystore", key,
                                    "-storepass", "sample", "-alias", "sample"])
    digest = hashlib.sha256(cert).hexdigest()
    print(key.stem, "signer_sha256", digest)
    return digest


def launcher(tmp):
    source = tmp / "Fixture.java"
    source.write_text("""package org.yezi.sample;
public final class Fixture extends android.app.Activity {
    @Override protected void onCreate(android.os.Bundle state) {
        super.onCreate(state);
        android.widget.TextView view = new android.widget.TextView(this);
        view.setGravity(android.view.Gravity.CENTER);
        view.setTextSize(24);
        try {
            android.content.pm.PackageInfo info = getPackageManager().getPackageInfo(getPackageName(), 0);
            view.setText(info.packageName + "\\n" + info.versionName + " #" + info.versionCode);
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            throw new IllegalStateException(e);
        }
        setContentView(view);
    }
}""")
    run(JAVA / "javac", "--release", "8", "-classpath", ANDROID, "-d", tmp, source)
    run(TOOLS / ("d8.bat" if WIN else "d8"), "--lib", ANDROID, "--min-api", "24",
        "--output", tmp, tmp / "org/yezi/sample/Fixture.class")


def generate(options, tmp):
    package = options.package
    out = options.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    key = tmp / "sample.p12"
    digest = sample_key(key)

    def build(name, identity=package, *, extra="", minimum=24, signed=True, runner=False, code=25, signer=key):
        manifest = tmp / "AndroidManifest.xml"
        test = ('<instrumentation android:name=".ReaderTest" android:targetPackage="org.yezi.readertest"/>'
                if runner else "")
        application = f'<application android:hasCode="{str(runner).lower()}"/>'
        if options.updates:
            application = """<application android:label="Yezi Fixture" android:allowBackup="false">
                <activity android:name="org.yezi.sample.Fixture" android:exported="true">
                    <intent-filter>
                        <action android:name="android.intent.action.MAIN"/>
                        <category android:name="android.intent.category.LAUNCHER"/>
                    </intent-filter>
                </activity>
            </application>"""
        manifest.write_text(f"""<manifest xmlns:android="http://schemas.android.com/apk/res/android"
            package="{identity}" android:versionCode="{code}" android:versionName="2.5.0" {extra}>
            <uses-sdk android:minSdkVersion="{minimum}" android:targetSdkVersion="{max(minimum, 36)}"/>
            {application}{test}</manifest>""")
        raw = tmp / "raw.apk"
        run(TOOLS / "aapt2", "link", "-I", ANDROID, "--manifest", manifest, "-o", raw)
        with ZipFile(raw, "a") as archive:
            if options.updates:
                archive.write(tmp / "classes.dex", "classes.dex")
                archive.writestr("assets/payload", bytes(max(4, options.mib) * 1024 * 1024))
            elif runner:
                archive.write(tmp / "classes.dex", "classes.dex")
                for sample in out.glob("*.apk"):
                    archive.write(sample, "assets/" + sample.name)
                archive.writestr("assets/identity", f"{package}\n{digest}".encode())
            elif name == "arm":
                archive.write(library, "lib/arm64-v8a/libsample.so")
            elif name == "misplaced":
                archive.write(library, "lib/x86_64/libsample.so")
            elif name == "truncated":
                archive.writestr("lib/arm64-v8a/libsample.so", library.read_bytes()[:32])
            elif name == "plain" and options.mib:
                archive.writestr("assets/payload", bytes(options.mib * 1024 * 1024))
        dest = out / (name + ".apk")
        if signed:
            aligned = tmp / "aligned.apk"
            run(TOOLS / "zipalign", "-f", "-P", "16", "4", raw, aligned)
            run(TOOLS / ("apksigner.bat" if WIN else "apksigner"), "sign", "--ks", signer,
                "--ks-pass", "pass:sample", "--min-sdk-version", "24", "--v4-signing-enabled", "false",
                "--out", dest, aligned)
        else:
            dest.write_bytes(raw.read_bytes())

    if options.updates:
        launcher(tmp)
        conflict = tmp / "conflict.p12"
        sample_key(conflict)
        for code in (24, 25, 26):
            build(str(code), code=code)
        build("conflict", code=27, signer=conflict)
        build("variant", "org.yezi.other", code=27)
        return

    source = tmp / "sample.c"
    source.write_text("int sample(void) { return 25; }")
    library = tmp / "libsample.so"
    run(CLANG, "--target=aarch64-linux-android24", "-shared", "-fPIC", source, "-o", library)
    build("plain")
    build("arm")
    build("misplaced")
    build("truncated")
    build("wrong", "org.yezi.other")
    build("feature", extra='split="feature" android:isFeatureSplit="true"')
    build("required", extra='android:isSplitRequired="true"')
    build("future", minimum=37)
    build("unsigned", signed=False)
    (out / "disguised.apk").write_bytes(b"<html>not an APK</html>")
    (out / "broken.apk").write_bytes((out / "plain.apk").read_bytes()[:256])
    if options.classes:
        reader(options.classes, tmp)
        build("reader-test", "org.yezi.readertest", runner=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("--package", default="org.yezi.fixture")
    parser.add_argument("--mib", type=int, default=0)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--classes", type=Path)
    mode.add_argument("--updates", action="store_true")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z]\w*(\.[a-zA-Z]\w*)+", args.package):
        parser.error("invalid package name")
    with tempfile.TemporaryDirectory() as directory:
        generate(args, Path(directory))
    for path in sorted(args.output.glob("*.apk")):
        print(path.name, path.stat().st_size, hashlib.sha256(path.read_bytes()).hexdigest())
