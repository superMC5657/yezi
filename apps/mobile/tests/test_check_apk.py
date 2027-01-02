"""Negative controls for the APK acceptance checks. No SDK, device or signing key needed."""
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import check_apk as apk


BADGING = """package: name='com.yezi.mobile.test' versionCode='4004' versionName='0.4.3'
minSdkVersion:'24'
targetSdkVersion:'36'
application-label:'叶子测试'
uses-permission: name='android.permission.INTERNET'
uses-permission: name='android.permission.ACCESS_NETWORK_STATE'
uses-permission: name='com.yezi.mobile.test.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION'
"""

BROWSE = """E: application (line=1)
  A: android:allowBackup(0x1)=false
  A: android:fullBackupContent(0x6)=false
  A: android:dataExtractionRules(0x7)=@0x7f1
  A: android:usesCleartextTraffic(0x2)=false
  E: activity (line=2)
    A: android:name(0x3)="com.yezi.mobile.MainActivity"
    A: android:exported(0x4)=true
  E: provider (line=3)
    A: android:name(0x3)="androidx.startup.InitializationProvider"
    A: android:exported(0x4)=false
  E: provider (line=6)
    A: android:name(0x3)="androidx.core.content.FileProvider"
    A: android:exported(0x8)=false
    A: android:authorities(0x9)="com.yezi.mobile.test.clipboard"
  E: receiver (line=4)
    A: android:name(0x3)="androidx.profileinstaller.ProfileInstallReceiver"
    A: android:exported(0x4)=true
    A: android:permission(0x5)="android.permission.DUMP"
"""

RESOURCES = "resource 0x7f1 xml/data_extraction_rules\n    () (file) res/aa.xml type=XML"
DOMAINS = "root file database sharedpref external device_root device_file device_database device_sharedpref"
EXCLUDE = "".join(f'E: exclude\n  A: domain="{domain}"\n  A: path="."\n' for domain in DOMAINS.split())
POLICY = f"E: data-extraction-rules\nE: cloud-backup\n{EXCLUDE}E: device-transfer\n{EXCLUDE}"


class CandidateTests(unittest.TestCase):
    def test_android_registry_cannot_hide_a_second_table_or_duplicate(self):
        registry = "tauri::generate_handler![session::read, device::probe,]"
        commands = {"read", "probe"}
        apk.check_handlers(registry, commands)
        for invalid in ("", registry + "tauri::generate_handler![other]",
                        registry.replace("probe", "read,probe"), registry.replace("probe", "other")):
            with self.subTest(source=invalid), self.assertRaises(SystemExit):
                apk.check_handlers(invalid, commands)

    @patch.dict("os.environ", ANDROID_HOME="sdk")
    @patch("subprocess.check_output")
    def test_jni_method_must_keep_its_instance_signature(self, dump):
        from unittest.mock import Mock
        archive = Mock()
        archive.namelist.return_value = ["classes.dex"]
        archive.read.return_value = b""
        xml = (b'<api><package name="com.yezi.mobile"><class name="TauriActivity">'
               b'<method name="getPluginManager" return="app.tauri.plugin.PluginManager" '
               b'static="false" visibility="public"></method></class></package></api>')
        dump.return_value = xml
        apk.check_jni_bridge(archive)
        for bad in (xml.replace(b"getPluginManager", b"a"), xml.replace(b"false", b"true"),
                    xml.replace(b"app.tauri.plugin.PluginManager", b"java.lang.Object"),
                    xml.replace(b"</method>", b"<parameter/></method>")):
            dump.return_value = bad
            with self.subTest(bad=bad), self.assertRaisesRegex(SystemExit, "Missing JNI"):
                apk.check_jni_bridge(archive)

    def test_only_isolated_releases(self):
        self.assertEqual(apk.check_identity(BADGING, True), ("com.yezi.mobile.test", 4004, "0.4.3"))
        for invalid in (BADGING.replace(".test'", "'"), BADGING + "application-debuggable\n",
                        BADGING.replace("叶子测试", "叶子"), BADGING.replace("'24'", "'26'")):
            with self.subTest(invalid=invalid), self.assertRaises(SystemExit):
                apk.check_identity(invalid, True)

    @patch.object(apk, "check_acl")
    @patch.object(apk, "check_apk", return_value=(4004, "0.4.3"))
    @patch.object(apk, "check_signature")
    def test_hash_and_upgrade_pair(self, verify, contents, acl):
        # Only the file hash and version comparisons are under test here.
        path = Path(__file__)
        args = SimpleNamespace(apk=path, previous=path, sha256="0" * 64, cert_sha256="a" * 64,
                               abi=["arm64-v8a"], test_release=True, browse=False,
                               version_code=4004, version_name="0.4.3")
        with patch("builtins.print"), self.assertRaisesRegex(SystemExit, "SHA-256 mismatch"):
            apk.check_candidate(args)
        verify.assert_not_called()
        args.sha256 = None
        for code in (4004, 4005):
            with patch.object(apk, "dump", return_value=BADGING.replace("4004", str(code))), \
                    patch("builtins.print"), self.assertRaisesRegex(SystemExit, "increasing versionCode"):
                apk.check_candidate(args)
        self.assertEqual(verify.call_count, 4)
        for call in verify.call_args_list:
            self.assertEqual(call.args[1], args.cert_sha256)

    def test_merged_manifest(self):
        def check(info, xml):
            with patch.object(apk, "dump", side_effect=[info, xml, RESOURCES, POLICY]), patch("builtins.print"):
                return apk.check_manifest(Path("test.apk"), browse=True, test_release=True)

        self.assertEqual(check(BADGING, BROWSE), (4004, "0.4.3"))
        for permission in ("QUERY_ALL_PACKAGES", "REQUEST_INSTALL_PACKAGES"):
            with self.subTest(permission=permission), self.assertRaisesRegex(SystemExit, "permissions"):
                check(BADGING + f"uses-permission: name='android.permission.{permission}'\n", BROWSE)
        for invalid in (BROWSE.replace("(0x1)=false", "(0x1)=true"), BROWSE.replace("(0x2)=false", "(0x2)=true"),
                        BROWSE.replace("dataExtractionRules", "missing"), BROWSE.replace("(0x6)=false", "(0x6)=true"),
                        BROWSE.replace("DUMP", "INTERNET"), BROWSE + "E: provider (line=5)\n",
                        BROWSE.replace("(0x8)=false", "(0x8)=true"), BROWSE.replace("test.clipboard", "test.files"),
                        BROWSE + "E: intent (line=5)\n"):
            with self.subTest(invalid=invalid), self.assertRaises(SystemExit):
                check(BADGING, invalid)

    def test_extraction_must_exclude_the_private_database_from_both_transports(self):
        for policy in (POLICY.replace('domain="file"', 'domain="root"', 1),
                       POLICY.replace("exclude", "include", 1), POLICY.replace('path="."', 'path="logs"'),
                       POLICY.split("E: device-transfer")[0]):
            with patch.object(apk, "dump", side_effect=[RESOURCES, policy]), self.assertRaises(SystemExit):
                apk.check_backups(Path("test.apk"), BROWSE)

    def test_entries_reject_wrong_abi_duplicates_desktop_and_signing_material(self):
        names = ["assets/tauri.conf.json", "assets/dexopt/baseline.prof", "assets/dexopt/baseline.profm",
                 "lib/arm64-v8a/libyezi_mobile.so"]
        self.assertEqual(apk.check_entries(names, ["arm64-v8a"], True), set(names))
        for extra in (names[0], "assets/extra", "lib/x86_64/libyezi_mobile.so", "lib/arm64-v8a/libother.so",
                      "res/raw/bun", "plugins/index.json", "latest-preview.json", "test.p12"):
            with self.subTest(extra=extra), self.assertRaises(SystemExit):
                apk.check_entries(names + [extra], ["arm64-v8a"], True)

    def test_optimized_library_requires_the_full_grants_and_matching_abi(self):
        header = b"\x7fELF\x02\x01".ljust(16, b"\0") + b"\x03\0\x3e\0"
        data = header + b"Java_com_yezi_mobile_Rust_ipc\0" + b"\0".join(g.encode() for g in apk.GRANTS)
        with patch("builtins.print"):
            apk.check_library(SimpleNamespace(read=lambda _: data), "x86_64", True)
        for invalid in (data.replace(b"allow-device-info", b"device_i\0ice_info"),
                        data.replace(b"allow-mobile-account", b"allow-oauth-device-poll"),
                        data.replace(b"allow-account-action", b"allow-open-url"),
                        data.replace(b"Java_", b""), data + b"plugin_action", data + b"org.yezi.fixture",
                        data + b"127.0.0.1:18706", data + b"mirror.fixture.invalid"):
            with self.subTest(invalid=invalid), self.assertRaises(SystemExit):
                apk.check_library(SimpleNamespace(read=lambda _: invalid), "x86_64", True)
        with self.assertRaisesRegex(SystemExit, "ELF64"):
            apk.check_library(SimpleNamespace(read=lambda _: data), "arm64-v8a", True)

    @patch.dict("os.environ", ANDROID_HOME="sdk", JAVA_HOME="jdk")
    @patch("subprocess.run")
    @patch("subprocess.check_output")
    def test_wrong_extra_or_missing_certificate_and_no_v2(self, verify, align):
        cert = "a" * 64
        v2 = "Verified using v2 scheme (APK Signature Scheme v2): true\n"
        signer = f"Signer #1 certificate SHA-256 digest: {cert}\n"
        verify.return_value = (v2 + signer).encode()
        with patch("builtins.print"):
            apk.check_signature(Path("test.apk"), cert)
            align.assert_called_once_with(
                [apk.tools() / "zipalign", "-c", "-P", "16", "4", Path("test.apk")], check=True)
            verify.assert_called_once_with(
                [Path("jdk/bin/java"), "-jar", apk.tools() / "lib/apksigner.jar",
                 "verify", "--verbose", "--print-certs", Path("test.apk")])
        for report in (v2 + signer.replace(cert, "b" * 64), v2 + signer * 2, v2, signer):
            verify.return_value = report.encode()
            with self.subTest(report=report), self.assertRaises(SystemExit):
                apk.check_signature(Path("test.apk"), cert)


if __name__ == "__main__":
    unittest.main()
