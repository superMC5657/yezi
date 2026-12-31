"""Verify the Tauri Android debug package and the generated command grants from the same build."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
from zipfile import ZipFile

SHELL = Path(__file__).resolve().parents[1] / "src-tauri"
PACKAGE = "com.yezi.mobile.debug"
COMMANDS = {"get_startup_snapshot", "refresh_catalog", "device_info", "browse_home", "browse_apps",
            "favorite_apps", "toggle_favorite", "browse_detail", "catalog_icon",
            "apk_downloads", "start_apk_download", "cancel_apk_download",
            "apk_installs", "install_apk", "install_permission", "install_settings",
            "preview_apk_install", "preview_apk_link", "manage_apk", "check_apk_updates"}


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def dex_classes(data):
    # A descriptor in the DEX string table alone may just be a reference to a missing class.
    def u32(offset):
        return struct.unpack_from("<I", data, offset)[0]

    string_ids, type_ids = u32(60), u32(68)
    count, definitions = u32(96), u32(100)
    for index in range(count):
        type_id = u32(definitions + index * 32)
        string_id = u32(type_ids + type_id * 4)
        start = u32(string_ids + string_id * 4)
        while data[start] & 0x80:  # skip the ULEB128 UTF-16 length
            start += 1
        yield data[start + 1:data.index(0, start + 1)]


def check_acl():
    schemas = SHELL / "gen/schemas"
    manifest = json.loads((schemas / "acl-manifests.json").read_bytes())["__app-acl__"]
    grants = json.loads((schemas / "capabilities.json").read_bytes())
    require(set(grants) == {"local-main"}, "Unexpected capability")
    grant = grants["local-main"]
    require(grant.get("local") and not grant.get("remote") and not grant.get("webviews")
            and grant["windows"] == ["main"] and grant["platforms"] == ["android"],
            "Capability must be limited to the local Android window")
    allowed = {"allow-" + command.replace("_", "-") for command in COMMANDS}
    require(set(grant["permissions"]) == allowed,
            "Unexpected command grant")
    commands = {name for key in allowed for name in manifest["permissions"][key]["commands"]["allow"]}
    require(commands == COMMANDS, f"Unexpected app commands: {commands}")
    print("Local main:", sorted(commands))


def check_manifest(path, browse):
    aapt = Path(os.environ["ANDROID_HOME"]) / "build-tools/36.0.0/aapt2"
    badging = subprocess.check_output([aapt, "dump", "badging", path]).decode("utf8")
    require(f"package: name='{PACKAGE}'" in badging and "application-debuggable" in badging,
            "Expected an isolated debug build")
    require("minSdkVersion:'24'" in badging and "targetSdkVersion:'36'" in badging, "Unexpected API level")
    permissions = set(re.findall(r"uses-permission[^:]*: name='([^']+)'", badging))
    allowed = {"android.permission.INTERNET", "android.permission.ACCESS_NETWORK_STATE",
               PACKAGE + ".DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"}
    if not browse:
        allowed.add("android.permission.REQUEST_INSTALL_PACKAGES")
        allowed.add("android.permission.REQUEST_DELETE_PACKAGES")
    require(permissions == allowed, str(permissions))
    tree = subprocess.check_output([aapt, "dump", "xmltree", path, "--file", "AndroidManifest.xml"]).decode()
    blocks = re.split(r"(?m)^\s*E: ", tree)
    receivers = [b for b in blocks if b.startswith("receiver ") and '"com.yezi.mobile.InstallReceiver"' in b]
    require(len(receivers) == int(not browse) and all(re.search(r":exported\(\w+\)=false", b) for b in receivers),
            "Installation callback must be private and only available on installer builds")
    packages = {re.search(r':name\(\w+\)="([^"]+)"', b).group(1) for b in blocks if b.startswith("package ")}
    entries = json.loads((SHELL.parents[2] / "assets/data/catalog.json").read_bytes())
    expected = {name for app in entries for name in app.get("identifiers", {}).get("android", [])
                if re.fullmatch(r"[a-zA-Z][a-zA-Z0-9_]*(\.[a-zA-Z][a-zA-Z0-9_]*)+", name)}
    require(packages == (set() if browse else expected) and "E: intent " not in tree,
            "Visibility must be limited to seed package names on installer builds")
    print("Installer:", not browse, "named packages:", len(packages), "private callbacks:", len(receivers))
    print(badging.splitlines()[0], sorted(permissions))


def check_apk(path, abi, browse):
    check_manifest(path, browse)
    with ZipFile(path) as archive:
        names = set(archive.namelist())
        require({n for n in names if n.startswith("assets/")} == {"assets/tauri.conf.json"},
                "Unexpected bundled resources")
        config = json.loads(archive.read("assets/tauri.conf.json"))
        require(not config.get("plugins") and config["app"]["windows"][0]["url"] == "index.html",
                "Unexpected plugin or web entry")
        require("res/mipmap-anydpi-v26/ic_launcher.xml" in names and
                sum(n.endswith("/ic_launcher.png") for n in names) == 5, "Incomplete launcher icons")
        classes = {cls for name in names if name.endswith(".dex") for cls in dex_classes(archive.read(name))}
        for cls in (b"Landroidx/startup/R$string;", b"Lcom/yezi/mobile/MainActivity;", b"Lcom/yezi/mobile/DeviceInfo;"):
            require(cls in classes, f"Missing class definition: {cls}")
        if not browse:
            require(b"Lcom/yezi/mobile/InstallReceiver;" in classes, "Missing installer callback")
        lib = f"lib/{abi}/libyezi_mobile.so"
        require({n for n in names if n.startswith("lib/")} == {lib}, "Unexpected ABI or native library")
        binary = archive.read(lib)
        machine = {"arm64-v8a": 183, "x86_64": 62}[abi]
        require(binary.startswith(b"\x7fELF\x02\x01") and struct.unpack_from("<HH", binary, 16) == (3, machine),
                "Expected ELF64 shared library for " + abi)
        require(b"Java_com_yezi_mobile_" in binary and all(cmd.encode() in binary for cmd in COMMANDS),
                "Missing Android entry point or command")
    print(lib, len(binary), "bytes,", len(classes), "classes, adaptive and five legacy icons")
    print("SHA-256", hashlib.sha256(path.read_bytes()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("apk", type=Path)
    parser.add_argument("abi", choices=["arm64-v8a", "x86_64"])
    parser.add_argument("--browse", action="store_true", help="Expect a build with -PyeziInstall=false")
    args = parser.parse_args()
    check_acl()
    check_apk(args.apk, args.abi, args.browse)
