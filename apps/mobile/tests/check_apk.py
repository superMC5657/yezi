"""Verify a debug or signed test APK and the generated command grants from the same build."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from zipfile import ZipFile

SHELL = Path(__file__).resolve().parents[1] / "src-tauri"
PACKAGE = "com.yezi.mobile"
MACHINES = {"arm64-v8a": 183, "x86_64": 62}
COMMANDS = {"get_startup_snapshot", "refresh_catalog", "device_info", "browse_home", "browse_apps",
            "browse_categories", "search_history", "search_online", "trend_board", "trend_cards", "app_platforms",
            "favorite_apps", "toggle_favorite", "browse_detail", "app_actions", "catalog_icon",
            "similar_apps", "recent_views", "confirmed_icons", "icon_source",
            "readme_page", "prepare_readme", "readme_image", "hand_off",
            "file_exports", "start_file_export", "cancel_file_export", "stop_saving_export", "save_file_export",
            "apk_downloads", "start_apk_download", "cancel_apk_download",
            "apk_installs", "install_apk", "install_permission", "install_settings",
            "preview_apk_install", "preview_apk_link", "manage_apk", "check_apk_updates",
            "save_appearance", "settings_anchor", "apply_theme",
            "network_settings", "switch_mirror", "test_proxy",
            "catalog_sources", "save_catalog_sources", "pick_catalog_document", "acknowledge_catalog",
            "mobile_account", "account_action"}
GRANTS = {"allow-" + cmd.replace("_", "-") for cmd in COMMANDS}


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


def check_handlers(source, commands):
    # Both channels use the same Android registry and recheck each restricted action.
    handlers = re.findall(r"tauri::generate_handler!\s*\[(.*?)\]", source, re.S)
    require(len(handlers) == 1, "Expected one shared Android command registry")
    names = [item.strip().split("::")[-1] for item in handlers[0].split(",") if item.strip()]
    require(len(names) == len(commands) and set(names) == commands,
            "Registered handlers must match the generated Android grants")


def check_acl():
    schemas = SHELL / "gen/schemas"
    manifest = json.loads((schemas / "acl-manifests.json").read_bytes())["__app-acl__"]
    grants = json.loads((schemas / "capabilities.json").read_bytes())
    require(set(grants) == {"local-main"}, "Unexpected capability")
    grant = grants["local-main"]
    require(grant.get("local") and not grant.get("remote") and not grant.get("webviews")
            and grant["windows"] == ["main"] and grant["platforms"] == ["android"],
            "Capability must be limited to the local Android window")
    require(set(grant["permissions"]) == GRANTS,
            "Unexpected command grant")
    commands = {name for key in GRANTS for name in manifest["permissions"][key]["commands"]["allow"]}
    require(commands == COMMANDS, f"Unexpected app commands: {commands}")
    check_handlers((SHELL / "src/lib.rs").read_text(encoding="utf8"), commands)
    frontend = (SHELL.parent / "src/commands.ts").read_text(encoding="utf8")
    table = re.search(r"export const CMD\s*=\s*\{(.*?)\}\s*as const", frontend, re.S)
    require(table and set(re.findall(r":\s*'([a-z_]+)'", table[1])) == commands,
            "Frontend commands must match the generated Android grants")
    print("Local main:", sorted(commands))


def tools():
    return Path(os.environ["ANDROID_HOME"]) / "build-tools/36.0.0"


def apksigner():
    return [Path(os.environ["JAVA_HOME"]) / "bin/java", "-jar", tools() / "lib/apksigner.jar"]


def check_alignment(path):
    subprocess.run([tools() / "zipalign", "-c", "-P", "16", "4", path], check=True)


def dump(path, kind, *args):
    return subprocess.check_output([tools() / "aapt2", "dump", kind, path, *args]).decode()


def check_identity(badging, test_release):
    package = PACKAGE + (".test" if test_release else ".debug")
    match = re.search(r"^package: name='([^']+)' versionCode='(\d+)' versionName='([^']+)'", badging)
    require(match and match[1] == package and int(match[2]) > 0, "Unexpected test package or version")
    require(("application-debuggable" in badging) == (not test_release), "Unexpected debug flag")
    require("application-label:'叶子测试'" in badging, "Missing test label")
    require("minSdkVersion:'24'" in badging and "targetSdkVersion:'36'" in badging, "Unexpected API level")
    return package, int(match[2]), match[3]


def check_backups(path, app):
    require(re.search(r":allowBackup\(\w+\)=false", app)
            and re.search(r":fullBackupContent\(\w+\)=false", app), "Backups must be disabled")
    reference = re.search(r":dataExtractionRules\(\w+\)=@(0x\w+)", app)
    require(reference, "Missing data extraction policy")
    resource = re.search(r"resource " + reference[1] + r" xml/\S+\s+\(\) \(file\) (\S+)",
                         dump(path, "resources"))
    require(resource, "Missing data extraction resource")
    tree = dump(path, "xmltree", "--file", resource[1])
    blocks = re.split(r"(?m)^\s*E: ", tree)
    exclusions = {}
    section = None
    for block in blocks[1:]:
        name = block.split()[0]
        if name == "data-extraction-rules":
            continue
        if name in ("cloud-backup", "device-transfer"):
            section = name
            exclusions[section] = set()
            continue
        domain = re.search(r'A: domain="(\w+)"', block)
        require(section and name == "exclude" and domain and 'A: path="."' in block,
                "Unexpected data extraction rule")
        exclusions[section].add(domain[1])
    domains = {"root", "file", "database", "sharedpref", "external",
               "device_root", "device_file", "device_database", "device_sharedpref"}
    require(exclusions == {"cloud-backup": domains, "device-transfer": domains},
            "Incomplete data extraction exclusions")


def check_manifest(path, browse, test_release):
    badging = dump(path, "badging")
    package, code, version = check_identity(badging, test_release)
    permissions = set(re.findall(r"uses-permission[^:]*: name='([^']+)'", badging))
    allowed = {"android.permission.INTERNET", "android.permission.ACCESS_NETWORK_STATE",
               package + ".DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"}
    if not browse:
        allowed.add("android.permission.REQUEST_INSTALL_PACKAGES")
        allowed.add("android.permission.REQUEST_DELETE_PACKAGES")
    require(permissions == allowed, f"Unexpected permissions: {sorted(permissions ^ allowed)}")
    tree = dump(path, "xmltree", "--file", "AndroidManifest.xml")
    blocks = re.split(r"(?m)^\s*E: ", tree)
    app = next(b for b in blocks if b.startswith("application "))
    check_backups(path, app)
    clipboard = [b for b in blocks if b.startswith("provider ")
                 and f'"{package}.clipboard"' in b and '"androidx.core.content.FileProvider"' in b]
    require(len(clipboard) == 1 and re.search(r":exported\(\w+\)=false", clipboard[0]),
            "Copied images need one private provider")
    if test_release:
        require(re.search(r":usesCleartextTraffic\(\w+\)=false", app)
                and ":networkSecurityConfig(" not in app, "Unexpected network policy")
        providers = [b for b in blocks if b.startswith("provider ")]
        startup = [b for b in providers if '"androidx.startup.InitializationProvider"' in b]
        require(len(providers) == 2 and len(startup) == 1
                and re.search(r":exported\(\w+\)=false", startup[0]), "Unexpected provider")
        exported = [b for b in blocks if re.search(r":exported\(\w+\)=true", b)]
        require(len(exported) == 2
                and any('"com.yezi.mobile.MainActivity"' in b for b in exported)
                and any('"androidx.profileinstaller.ProfileInstallReceiver"' in b
                        and re.search(r':permission\(\w+\)="android.permission.DUMP"', b) for b in exported),
                "Unexpected exported component")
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
    return code, version


def check_signature(path, expected):
    # Invoke the SDK's verifier directly, including on Windows with spaces in the APK path.
    report = subprocess.check_output(
        [*apksigner(), "verify", "--verbose", "--print-certs", path]
    ).decode(errors="replace")
    certs = re.findall(r"Signer #\d+ certificate SHA-256 digest: ([a-fA-F0-9]{64})\b", report)
    require(certs == [expected], "Expected one signer with the pinned test certificate")
    require("Verified using v2 scheme (APK Signature Scheme v2): true" in report, "Missing v2 signature")
    check_alignment(path)
    print(path.name, "v2 verified, certificate SHA-256", expected)


def check_icons(resources, names):
    # The release optimizer shortens file paths. Resolve each density through resources.arsc.
    launcher = re.search(r" mipmap/ic_launcher\r?\n((?:[ \t]+\([^\n]+\n)+)", resources)
    require(launcher, "Missing launcher resource")
    icons = dict(re.findall(r"\(([\w-]+)\) \(file\) (\S+)", launcher[1]))
    require(all(icons.get(density, "").endswith(".png") for density in
                ("mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi"))
            and icons.get("anydpi-v26", "").endswith(".xml")
            and set(icons.values()) <= names, "Incomplete launcher icons")


def check_library(archive, abi, test_release):
    lib = f"lib/{abi}/libyezi_mobile.so"
    binary = archive.read(lib)
    require(binary.startswith(b"\x7fELF\x02\x01") and struct.unpack_from("<HH", binary, 16) == (3, MACHINES[abi]),
            "Expected ELF64 shared library for " + abi)
    # LLVM can emit short command strings as multiple immediates in optimized x86_64 code.
    # Verify the compiled permission identifiers and match handlers to the generated ACL above.
    require(not any(value in binary for value in (b"org.yezi.fixture", b"127.0.0.1:18706", b"mirror.fixture.invalid")),
            "Unexpected isolated replay fixture in packaged library")
    markers = GRANTS if test_release else COMMANDS
    require(b"Java_com_yezi_mobile_" in binary and all(cmd.encode() in binary for cmd in markers),
            "Missing Android entry point or command")
    require(not any(cmd in binary for cmd in (b"plugin_action", b"plugin_reference", b"plugin_preview",
                                              b"client_update_check", b"client_update_download",
                                              b"client_update_restart", b"launch_terminal")),
            "Unexpected desktop command")
    print(lib, len(binary), "bytes")


def check_entries(entries, abis, test_release):
    names = set(entries)
    require(len(names) == len(entries), "Duplicate APK entries")
    assets = {"assets/tauri.conf.json"}
    if test_release:
        assets.update({"assets/dexopt/baseline.prof", "assets/dexopt/baseline.profm"})
    require({n for n in names if n.startswith("assets/")} == assets, "Unexpected bundled resources")
    require({n for n in names if n.startswith("lib/")} == {f"lib/{abi}/libyezi_mobile.so" for abi in abis},
            "Unexpected ABI or native library")
    require(not any(re.search(r"(^|/)(?:bun(?:\.exe)?|plugin\.json|plugins|latest(?:-[\w-]+)?\.json)(?:/|$)"
                              r"|\.(?:jks|keystore|p12|key|pem|apk|exe|dll|msi|dmg|deb|rpm)$", n, re.I)
                    for n in names), "Unexpected desktop or signing material")
    return names


def check_jni_bridge(archive):
    # JNI looks up this exact instance method. A class name alone survives R8 renaming its methods.
    with tempfile.TemporaryDirectory() as tmp:
        dex = Path(tmp) / "classes.dex"
        for name in archive.namelist():
            if not re.fullmatch(r"classes\d*\.dex", name):
                continue
            dex.write_bytes(archive.read(name))
            api = ET.fromstring(subprocess.check_output([tools() / "dexdump", "-l", "xml", dex]))
            for method in api.findall("./package[@name='com.yezi.mobile']/class[@name='TauriActivity']/method"):
                if (method.get("name") == "getPluginManager" and method.get("return") == "app.tauri.plugin.PluginManager"
                        and method.get("static") == "false" and method.get("visibility") == "public"
                        and method.find("parameter") is None):
                    return
    raise SystemExit("Missing JNI method TauriActivity.getPluginManager()")


def check_apk(path, abis, browse, test_release):
    code, version = check_manifest(path, browse, test_release)
    with ZipFile(path) as archive:
        names = check_entries(archive.namelist(), abis, test_release)
        config = json.loads(archive.read("assets/tauri.conf.json"))
        windows = config["app"]["windows"]
        security = config["app"]["security"]
        require(not config.get("plugins") and not config["bundle"]["createUpdaterArtifacts"]
                and len(windows) == 1 and windows[0]["label"] == "main" and windows[0]["url"] == "index.html",
                "Unexpected plugin, updater or web entry")
        require(security["freezePrototype"] and not security["assetProtocol"]["enable"]
                and not security["dangerousDisableAssetCspModification"]
                and security["csp"] == json.loads((SHELL / "tauri.conf.json").read_bytes())["app"]["security"]["csp"],
                "Unexpected WebView security policy")
        check_icons(dump(path, "resources"), names)
        if test_release:
            check_jni_bridge(archive)
        classes = {cls for name in names if name.endswith(".dex") for cls in dex_classes(archive.read(name))}
        for cls in (b"Landroidx/startup/InitializationProvider;", b"Lcom/yezi/mobile/MainActivity;",
                    b"Lcom/yezi/mobile/DeviceInfo;"):
            require(cls in classes, f"Missing class definition: {cls}")
        if not test_release:
            require(b"Landroidx/startup/R$string;" in classes, "Missing debug startup resource class")
        if not browse:
            require(b"Lcom/yezi/mobile/InstallReceiver;" in classes, "Missing installer callback")
        for abi in abis:
            check_library(archive, abi, test_release)
    print(len(classes), "classes, adaptive and five legacy icons")
    return code, version


def check_candidate(args):
    digest = hashlib.sha256(args.apk.read_bytes()).hexdigest()
    print(args.apk, args.apk.stat().st_size, "bytes, SHA-256", digest)
    if args.sha256:
        require(digest == args.sha256, "APK SHA-256 mismatch")
    if args.test_release:
        check_signature(args.apk, args.cert_sha256)
    check_acl()
    code, version = check_apk(args.apk, args.abi, args.browse, args.test_release)
    if args.test_release:
        require((code, version) == (args.version_code, args.version_name), "Unexpected test release version")
    if args.previous:
        check_signature(args.previous, args.cert_sha256)
        _, old_code, _ = check_identity(dump(args.previous, "badging"), True)
        require(old_code < code, "Expected increasing versionCode")
        print("Prior test APK", old_code, "->", code, "prior SHA-256", hashlib.sha256(args.previous.read_bytes()).hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("apk", type=Path)
    parser.add_argument("abi", choices=list(MACHINES), nargs="+")
    parser.add_argument("--browse", action="store_true", help="Expect a build with -PyeziInstall=false")
    parser.add_argument("--sha256", type=str.lower, help="Expected APK SHA-256 in hex")
    parser.add_argument("--test-release", action="store_true", help="Expect a signed -PyeziTestVersionCode=N release")
    parser.add_argument("--cert-sha256", type=str.lower, help="Expected test signer certificate SHA-256 in hex")
    parser.add_argument("--version-name")
    parser.add_argument("--version-code", type=int)
    parser.add_argument("--previous", type=Path, help="Verify a prior test APK signed by the same certificate")
    args = parser.parse_args()
    pins = (args.cert_sha256, args.version_code, args.version_name)
    if args.test_release and not all(pins):
        parser.error("--test-release requires --cert-sha256, --version-code and --version-name")
    if not args.test_release and (any(pins) or args.previous):
        parser.error("Signer, version and prior APK checks require --test-release")
    check_candidate(args)
