"""Offline Android 16 Yezi03 emulator baseline. Use only a fresh install of the local test APK."""
import hashlib
from pathlib import Path
import subprocess
import sys
from time import perf_counter, sleep

apk, output = map(Path, sys.argv[1:])
pkg = "com.yezi.mobile"
adb = ["adb", "-s", "emulator-5578"]


def read(*args):
    return subprocess.check_output(adb + list(args), timeout=15).decode().strip()


def shell(*args):
    return read("shell", *args)


def require(value):
    if not value:
        raise RuntimeError("Expected isolated Yezi03 test conditions")


require(read("emu", "avd", "name").splitlines()[0] == "Yezi03")
require(shell("settings", "get", "global", "airplane_mode_on") == "1")
require(shell("getprop", "ro.build.version.sdk") == "36")
require(shell("getprop", "ro.product.cpu.abi") == "x86_64")
require(shell("wm", "size") == "Physical size: 1080x2400")
require(shell("wm", "density") == "Physical density: 420")
require(shell("settings", "get", "system", "font_scale") == "1.0")
installed = shell("pm", "path", pkg).removeprefix("package:")
digest = hashlib.sha256(apk.read_bytes()).hexdigest()
require(shell("sha256sum", installed).split()[0] == digest)
output.mkdir(parents=True, exist_ok=False)
print(digest, apk.stat().st_size, flush=True)


def capture(prefix):
    data = subprocess.check_output(adb + ["exec-out", "screencap", "-p"], timeout=8)
    elapsed = round((perf_counter() - start) * 1000)
    (output / f"{prefix}-{elapsed:05d}.png").write_bytes(data)


for run in range(4):
    shell("input", "keyevent", "KEYCODE_HOME")
    sleep(1)
    shell("am", "force-stop", pkg)
    sleep(1)
    start = perf_counter()
    proc = subprocess.Popen(adb + ["shell", "am", "start", "-W", "-a", "android.intent.action.MAIN",
                                   "-c", "android.intent.category.LAUNCHER",
                                   "-n", pkg + "/com.yezi.mobile.MainActivity"], stdout=subprocess.PIPE)
    while perf_counter() - start < 3.5:
        capture(f"cold{run}")
    info = proc.communicate(timeout=10)[0].decode()
    print(run, info, flush=True)
    require("LaunchState: COLD" in info and shell("pidof", pkg))
    require(pkg + "/com.yezi.mobile.MainActivity" in shell("dumpsys", "window"))
    if run == 0:
        continue
    shell("input", "tap", "541", "2190")
    sleep(2)
    capture(f"list{run}")
    shell("dumpsys", "gfxinfo", pkg, "reset")
    for _ in range(3):
        for first, last in [(1740, 700), (700, 1740)]:
            shell("input", "swipe", "540", str(first), "540", str(last), "550")
            sleep(0.5)
    sleep(1)
    gfx = shell("dumpsys", "gfxinfo", pkg, "framestats")
    mem = shell("dumpsys", "meminfo", pkg)
    capture(f"end{run}")
    for name, text in [("gfx", gfx), ("mem", mem)]:
        (output / f"{name}{run}.txt").write_text(text, encoding="utf-8")
    print([line.strip() for line in (gfx + "\n" + mem).splitlines() if any(
        key in line for key in ("frames rendered", "Janky frames:", "percentile:", "TOTAL PSS:"))][:9],
        flush=True)
