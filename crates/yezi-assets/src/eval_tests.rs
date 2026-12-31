use super::*;
use std::collections::HashMap;

// 交叉编译测试时也能校验真实目标，无需运行 Android 二进制。
#[cfg(target_os = "android")]
const _: () = {
    assert!(matches!(TargetHost::current().os, DetectedOs::Android));
    assert!(matches!(
        yezi_model::CatalogItem::current_platform_key().as_bytes(),
        b"android"
    ));
};

#[test]
fn asset_host_agrees_with_catalog_platform() {
    let os = std::env::consts::OS;
    if matches!(os, "windows" | "linux" | "macos" | "android") {
        assert_eq!(TargetHost::current().os.as_str(), os);
        assert_eq!(yezi_model::CatalogItem::current_platform_key(), os);
    }
}

fn mk_raw<'a>(items: &[(&'a str, u64)]) -> Vec<RawAsset<'a>> {
    items
        .iter()
        .map(|&(name, size_bytes)| RawAsset {
            upstream_id: None,
            name,
            download_url: "https://example.com/dl",
            size_bytes,
        })
        .collect()
}

fn find_asset<'a>(res: &'a AnalyzedRelease, name: &str) -> &'a yezi_model::models::ReleaseAsset {
    res.assets
        .iter()
        .find(|a| a.name == name)
        .unwrap_or_else(|| {
            panic!(
                "expected asset `{name}` in {:?}",
                res.assets.iter().map(|a| &a.name).collect::<Vec<_>>()
            )
        })
}

fn recommended_name(res: &AnalyzedRelease) -> &str {
    res.assets
        .iter()
        .find(|a| a.recommended)
        .map(|a| a.name.as_str())
        .expect("expected one recommended asset")
}

#[test]
fn eval_motrix_v2_5_2_multi_host_and_cache_heal() {
    let raw_items: &[(&str, u64)] = &[
        ("latest-mac.yml", 490),
        ("latest.yml", 500),
        ("latest-linux.yml", 833),
        ("Motrix-2.5.2-13-dsm-arm64.spk", 58_910_720),
        ("Motrix-2.5.2-13-dsm-x64.spk", 59_013_120),
        ("Motrix-2.5.2-fnos-arm64.fpk", 60_305_607),
        ("Motrix-2.5.2-fnos-x64.fpk", 60_089_921),
        ("Motrix-2.5.2-aarch64.flatpak", 98_639_296),
        ("Motrix-2.5.2-aarch64.pacman", 134_907_578),
        ("Motrix-2.5.2-arm64.AppImage", 132_416_899),
        ("Motrix-2.5.2-arm64.AppImage.zsync", 226_529),
        ("Motrix-2.5.2-arm64.dmg", 138_566_902),
        ("Motrix-2.5.2-arm64.dmg.blockmap", 146_600),
        ("Motrix-2.5.2-arm64.zip", 133_869_501),
        ("Motrix-2.5.2-arm64.zip.blockmap", 141_250),
        ("Motrix-2.5.2-win-arm64.zip", 165_230_436),
        ("Motrix-2.5.2-win.zip", 167_952_230),
        ("Motrix-2.5.2-x64.dmg", 146_000_185),
        ("Motrix-2.5.2-x64.dmg.blockmap", 154_760),
        ("Motrix-2.5.2-x64.pacman", 133_634_476),
        ("Motrix-2.5.2-x64.zip", 141_264_671),
        ("Motrix-2.5.2-x64.zip.blockmap", 151_629),
        ("Motrix-2.5.2-x86_64.AppImage", 132_090_047),
        ("Motrix-2.5.2-x86_64.AppImage.zsync", 225_971),
        ("Motrix-2.5.2-x86_64.flatpak", 104_257_704),
        ("Motrix-2.5.2.aarch64.rpm", 95_392_653),
        ("Motrix-2.5.2.x86_64.rpm", 100_117_217),
        ("Motrix-Native-Host-2.5.2-linux-x64.tar.gz", 416_352),
        ("Motrix-Setup-2.5.2-arm64.exe", 127_453_659),
        ("Motrix-Setup-2.5.2-arm64.exe.blockmap", 134_432),
        ("Motrix-Setup-2.5.2.exe", 133_536_257),
        ("Motrix-Setup-2.5.2.exe.blockmap", 140_893),
        ("Motrix_2.5.2_amd64.deb", 112_719_544),
        ("Motrix_2.5.2_arm64.deb", 107_629_756),
    ];
    let raw = mk_raw(raw_items);
    let chk = HashMap::new();

    // Windows x86_64: macOS zip 必须归入 macos，且隐式主架构 Setup.exe 推荐为首选
    let win_x64 = analyze_release(
        &raw,
        &chk,
        "Motrix",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(find_asset(&win_x64, "Motrix-2.5.2-x64.zip").os, "macos");
    assert_eq!(find_asset(&win_x64, "Motrix-2.5.2-arm64.zip").os, "macos");
    assert_eq!(
        find_asset(&win_x64, "Motrix-Setup-2.5.2.exe").arch,
        "x86_64"
    );
    assert_eq!(find_asset(&win_x64, "Motrix-2.5.2-win.zip").arch, "x86_64");
    assert_eq!(recommended_name(&win_x64), "Motrix-Setup-2.5.2.exe");
    assert!(win_x64
        .assets
        .iter()
        .all(|a| !a.name.ends_with(".spk") && !a.name.ends_with(".fpk")));
    assert_eq!(win_x64.platforms, vec!["windows", "macos", "linux"]);

    // Windows arm64
    let win_arm = analyze_release(
        &raw,
        &chk,
        "Motrix",
        TargetHost::new(DetectedOs::Windows, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&win_arm), "Motrix-Setup-2.5.2-arm64.exe");

    // macOS arm64 / x86_64
    let mac_arm = analyze_release(
        &raw,
        &chk,
        "Motrix",
        TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&mac_arm), "Motrix-2.5.2-arm64.dmg");

    let mac_x64 = analyze_release(
        &raw,
        &chk,
        "Motrix",
        TargetHost::new(DetectedOs::MacOS, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&mac_x64), "Motrix-2.5.2-x64.dmg");

    // Linux x86_64
    let lin_x64 = analyze_release(
        &raw,
        &chk,
        "Motrix",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&lin_x64), "Motrix-2.5.2-x86_64.AppImage");

    // 历史 DB 缓存自愈（已缺失 .blockmap 与 .yml）：依然依靠同 stem .dmg + 显式 win.zip 排他纠正为 macos
    let mut cached = win_x64.assets.clone();
    for a in &mut cached {
        if a.name == "Motrix-2.5.2-x64.zip" || a.name == "Motrix-2.5.2-arm64.zip" {
            a.os = "windows".to_string(); // 模拟缓存中的错误 OS 标注
        }
    }
    heal_release_assets_with_gate(
        &mut cached,
        "Motrix",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(
        cached
            .iter()
            .find(|a| a.name == "Motrix-2.5.2-x64.zip")
            .unwrap()
            .os,
        "macos"
    );
    assert_eq!(
        cached
            .iter()
            .find(|a| a.name == "Motrix-2.5.2-arm64.zip")
            .unwrap()
            .os,
        "macos"
    );
    assert_eq!(
        cached.iter().find(|a| a.recommended).unwrap().name,
        "Motrix-Setup-2.5.2.exe"
    );
}

#[test]
fn eval_localsend_v1_19_0_hyphen_arch_and_cli_demotion() {
    let raw = mk_raw(&[
        ("LocalSend-1.19.0-android-arm32v7.apk", 39_516_499),
        ("LocalSend-1.19.0-android-arm64v8.apk", 46_760_593),
        ("LocalSend-1.19.0-android-x64.apk", 49_115_738),
        ("LocalSend-1.19.0-linux-arm-64.deb", 24_608_686),
        ("LocalSend-1.19.0-linux-arm-64.tar.gz", 32_289_155),
        ("LocalSend-1.19.0-linux-x86-64.AppImage", 61_752_512),
        ("LocalSend-1.19.0-linux-x86-64.deb", 24_632_546),
        ("LocalSend-1.19.0-linux-x86-64.rpm", 18_170_328),
        ("LocalSend-1.19.0-linux-x86-64.tar.gz", 31_942_900),
        ("LocalSend-1.19.0-windows-arm-64.zip", 24_534_315),
        ("LocalSend-1.19.0-windows-x86-64.exe", 19_907_936),
        ("LocalSend-1.19.0-windows-x86-64.zip", 26_092_132),
        ("LocalSend-1.19.0.dmg", 52_878_051),
        ("LocalSend-CLI-1.19.0-linux-arm-64-musl.tar.gz", 4_724_167),
        ("LocalSend-CLI-1.19.0-linux-x86-64.tar.gz", 4_769_168),
    ]);
    let chk = HashMap::new();

    let win = analyze_release(
        &raw,
        &chk,
        "localsend",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(
        find_asset(&win, "LocalSend-1.19.0-windows-x86-64.exe").arch,
        "x86_64"
    );
    assert_eq!(
        find_asset(&win, "LocalSend-1.19.0-windows-arm-64.zip").arch,
        "aarch64"
    );
    assert_eq!(
        find_asset(&win, "LocalSend-1.19.0-android-arm32v7.apk").arch,
        "armv7"
    );
    assert_eq!(
        find_asset(&win, "LocalSend-1.19.0-android-arm64v8.apk").arch,
        "aarch64"
    );
    assert_eq!(
        find_asset(&win, "LocalSend-1.19.0-android-x64.apk").arch,
        "x86_64"
    );
    assert_eq!(
        recommended_name(&win),
        "LocalSend-1.19.0-windows-x86-64.exe"
    );

    let lin = analyze_release(
        &raw,
        &chk,
        "localsend",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(
        recommended_name(&lin),
        "LocalSend-1.19.0-linux-x86-64.AppImage"
    );
    let gui_tar_pos = lin
        .assets
        .iter()
        .position(|a| a.name == "LocalSend-1.19.0-linux-x86-64.tar.gz")
        .unwrap();
    let cli_tar_pos = lin
        .assets
        .iter()
        .position(|a| a.name == "LocalSend-CLI-1.19.0-linux-x86-64.tar.gz")
        .unwrap();
    assert!(
        gui_tar_pos < cli_tar_pos,
        "GUI tarball must outrank CLI companion tarball"
    );
}

#[test]
fn eval_herdr_bare_unix_binaries() {
    let raw = mk_raw(&[
        ("herdr-linux-aarch64", 26_600_000),
        ("herdr-linux-x86_64", 28_900_000),
        ("herdr-macos-aarch64", 21_500_000),
        ("herdr-macos-x86_64", 23_200_000),
        ("README-linux", 2_000_000),
        ("herdr-windows-x86_64", 25_000_000),
    ]);
    let chk = HashMap::new();

    let lin = analyze_release(
        &raw,
        &chk,
        "herdr",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(lin.platforms, vec!["macos", "linux"]);
    assert_eq!(lin.assets.len(), 4);
    assert_eq!(recommended_name(&lin), "herdr-linux-x86_64");

    let mac = analyze_release(
        &raw,
        &chk,
        "herdr",
        TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&mac), "herdr-macos-aarch64");
}

#[test]
fn eval_cosign_v3_1_6_keeps_all_architectures_and_picks_main_binary() {
    let raw = mk_raw(&[
        ("cosign-3.1.6-1.aarch64.rpm", 57_502_891),
        ("cosign-3.1.6-1.armv7hl.rpm", 58_454_005),
        ("cosign-3.1.6-1.ppc64le.rpm", 57_989_591),
        ("cosign-3.1.6-1.riscv64.rpm", 60_314_201),
        ("cosign-3.1.6-1.s390x.rpm", 61_758_648),
        ("cosign-3.1.6-1.x86_64.rpm", 62_785_021),
        ("cosign-darwin-amd64", 106_948_067),
        ("cosign-darwin-arm64", 99_904_258),
        ("cosign-linux-amd64", 98_000_000),
        ("gitsign-linux-amd64", 88_000_000),
    ]);
    let chk = HashMap::new();

    let lin = analyze_release(
        &raw,
        &chk,
        "cosign",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(find_asset(&lin, "cosign-3.1.6-1.armv7hl.rpm").arch, "armv7");
    assert_eq!(
        find_asset(&lin, "cosign-3.1.6-1.ppc64le.rpm").arch,
        "ppc64le"
    );
    assert_eq!(
        find_asset(&lin, "cosign-3.1.6-1.riscv64.rpm").arch,
        "riscv64"
    );
    assert_eq!(find_asset(&lin, "cosign-3.1.6-1.s390x.rpm").arch, "s390x");
    assert_eq!(recommended_name(&lin), "cosign-3.1.6-1.x86_64.rpm");

    let mac = analyze_release(
        &raw,
        &chk,
        "cosign",
        TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&mac), "cosign-darwin-arm64");
}

#[test]
fn eval_yt_dlp_musllinux_and_implicit_win_x64() {
    let raw = mk_raw(&[
        ("SHA2-256SUMS", 1_595),
        ("yt-dlp", 3_073_120),
        ("yt-dlp.exe", 23_627_865),
        ("yt-dlp.tar.gz", 6_020_329),
        ("yt-dlp_arm64.exe", 22_824_772),
        ("yt-dlp_linux", 41_184_064),
        ("yt-dlp_linux.zip", 41_243_981),
        ("yt-dlp_linux_aarch64", 40_807_480),
        ("yt-dlp_linux_armv7l.zip", 39_372_227),
        ("yt-dlp_macos", 37_478_576),
        ("yt-dlp_macos.zip", 54_175_412),
        ("yt-dlp_musllinux", 41_238_000),
        ("yt-dlp_musllinux_aarch64", 40_544_760),
        ("yt-dlp_win.zip", 23_918_721),
    ]);
    let chk = HashMap::new();

    let win = analyze_release(
        &raw,
        &chk,
        "yt-dlp",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(find_asset(&win, "yt-dlp.exe").arch, "x86_64");
    assert_eq!(recommended_name(&win), "yt-dlp.exe");

    let lin_x64 = analyze_release(
        &raw,
        &chk,
        "yt-dlp",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(find_asset(&lin_x64, "yt-dlp_musllinux").os, "linux");
    assert_eq!(
        find_asset(&lin_x64, "yt-dlp_musllinux").kind,
        "portable_binary"
    );
    assert_eq!(
        find_asset(&lin_x64, "yt-dlp_linux_armv7l.zip").arch,
        "armv7"
    );
    let glibc_pos = lin_x64
        .assets
        .iter()
        .position(|a| a.name == "yt-dlp_linux")
        .unwrap();
    let musl_pos = lin_x64
        .assets
        .iter()
        .position(|a| a.name == "yt-dlp_musllinux")
        .unwrap();
    let host = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    if let Some(runtime) = rank::LinuxRuntime::executing(host) {
        assert_eq!(musl_pos < glibc_pos, runtime == rank::LinuxRuntime::Musl);
    }
}

#[test]
fn eval_lazygit_v0_67_0_freebsd_excluded_and_32bit_armv6() {
    let raw = mk_raw(&[
        ("checksums.txt", 1_314),
        ("lazygit_0.67.0_darwin_arm64.tar.gz", 7_117_936),
        ("lazygit_0.67.0_darwin_x86_64.tar.gz", 7_665_888),
        ("lazygit_0.67.0_freebsd_32-bit.tar.gz", 7_127_964),
        ("lazygit_0.67.0_freebsd_arm64.tar.gz", 6_804_163),
        ("lazygit_0.67.0_freebsd_x86_64.tar.gz", 7_508_731),
        ("lazygit_0.67.0_linux_32-bit.tar.gz", 7_181_325),
        ("lazygit_0.67.0_linux_arm64.tar.gz", 6_841_043),
        ("lazygit_0.67.0_linux_armv6.tar.gz", 7_142_454),
        ("lazygit_0.67.0_linux_x86_64.tar.gz", 7_545_602),
        ("lazygit_0.67.0_windows_32-bit.zip", 7_481_959),
        ("lazygit_0.67.0_windows_arm64.zip", 6_942_464),
        ("lazygit_0.67.0_windows_x86_64.zip", 7_787_606),
    ]);
    let chk = HashMap::new();

    let win = analyze_release(
        &raw,
        &chk,
        "lazygit",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert!(win.assets.iter().all(|a| !a.name.contains("freebsd")));
    assert_eq!(
        find_asset(&win, "lazygit_0.67.0_windows_32-bit.zip").arch,
        "x86"
    );
    assert_eq!(
        find_asset(&win, "lazygit_0.67.0_linux_armv6.tar.gz").arch,
        "armv6"
    );
    assert_eq!(recommended_name(&win), "lazygit_0.67.0_windows_x86_64.zip");
}

#[test]
fn eval_ripgrep_triples_and_windows_gnu() {
    let raw = mk_raw(&[
        ("ripgrep-16.0.0-aarch64-apple-darwin.tar.gz", 1_750_703),
        ("ripgrep-16.0.0-aarch64-pc-windows-msvc.zip", 1_672_586),
        ("ripgrep-16.0.0-x86_64-pc-windows-gnu.zip", 1_700_000),
        ("ripgrep-16.0.0-x86_64-pc-windows-msvc.zip", 1_720_000),
        ("ripgrep-16.0.0-aarch64-unknown-linux-gnu.tar.gz", 1_857_628),
        (
            "ripgrep-16.0.0-armv7-unknown-linux-gnueabihf.tar.gz",
            1_783_543,
        ),
        ("ripgrep-16.0.0-i686-pc-windows-msvc.zip", 1_631_464),
        (
            "ripgrep-16.0.0-riscv64gc-unknown-linux-gnu.tar.gz",
            1_907_393,
        ),
    ]);
    let chk = HashMap::new();

    let win = analyze_release(
        &raw,
        &chk,
        "ripgrep",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(
        find_asset(&win, "ripgrep-16.0.0-x86_64-pc-windows-gnu.zip").os,
        "windows"
    );
    assert_eq!(
        find_asset(&win, "ripgrep-16.0.0-riscv64gc-unknown-linux-gnu.tar.gz").arch,
        "riscv64"
    );
    assert_eq!(
        find_asset(&win, "ripgrep-16.0.0-armv7-unknown-linux-gnueabihf.tar.gz").arch,
        "armv7"
    );
    assert_eq!(
        find_asset(&win, "ripgrep-16.0.0-i686-pc-windows-msvc.zip").arch,
        "x86"
    );
}

#[test]
fn eval_obsidian_v1_15_1_promotes_sibling_tarballs_and_rejects_asar() {
    let raw = mk_raw(&[
        ("Obsidian-1.15.1-arm64.AppImage", 139_388_112),
        ("obsidian-1.15.1-arm64.tar.gz", 131_605_825),
        ("Obsidian-1.15.1.apk", 14_971_407),
        ("Obsidian-1.15.1.AppImage", 138_240_796),
        ("obsidian-1.15.1.asar.gz", 8_562_390),
        ("Obsidian-1.15.1.dmg", 233_346_990),
        ("Obsidian-1.15.1.exe", 339_406_872),
        ("obsidian-1.15.1.tar.gz", 130_751_630),
        ("obsidian_1.15.1_amd64.deb", 107_976_848),
    ]);
    let chk = HashMap::new();

    let lin = analyze_release(
        &raw,
        &chk,
        "obsidian-releases",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert!(lin.assets.iter().all(|a| !a.name.ends_with(".asar.gz")));
    assert_eq!(find_asset(&lin, "obsidian-1.15.1.tar.gz").os, "linux");
    assert_eq!(find_asset(&lin, "obsidian-1.15.1.tar.gz").arch, "x86_64");
    assert_eq!(find_asset(&lin, "obsidian-1.15.1-arm64.tar.gz").os, "linux");
    assert_eq!(find_asset(&lin, "Obsidian-1.15.1.AppImage").arch, "x86_64");
    assert_eq!(recommended_name(&lin), "Obsidian-1.15.1.AppImage");
    assert_eq!(lin.platforms, vec!["windows", "macos", "linux", "android"]);
}

#[test]
fn eval_zed_v1_31_0_demotes_remote_server_companion() {
    let raw = mk_raw(&[
        ("bwrap-linux-aarch64.gz", 2_000_000),
        ("Zed-aarch64.dmg", 90_717_172),
        ("Zed-aarch64.exe", 59_335_488),
        ("zed-linux-aarch64.tar.gz", 88_123_149),
        ("zed-linux-x86_64.tar.gz", 93_625_712),
        ("zed-remote-server-windows-aarch64.zip", 33_666_078),
        ("zed-remote-server-windows-x86_64.zip", 36_889_829),
        ("Zed-x86_64.dmg", 99_789_599),
        ("Zed-x86_64.exe", 67_076_272),
    ]);
    let chk = HashMap::new();

    let win = analyze_release(
        &raw,
        &chk,
        "zed",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert!(win.assets.iter().all(|a| !a.name.starts_with("bwrap-")));
    assert_eq!(recommended_name(&win), "Zed-x86_64.exe");

    let mac = analyze_release(
        &raw,
        &chk,
        "zed",
        TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&mac), "Zed-aarch64.dmg");

    let lin = analyze_release(
        &raw,
        &chk,
        "zed",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&lin), "zed-linux-x86_64.tar.gz");
}

#[test]
fn eval_clash_verge_and_maccy_and_gitlab_zero_size() {
    let clash_raw = mk_raw(&[
        ("Clash.Verge-2.5.10-1.aarch64.rpm", 99_578_034),
        ("Clash.Verge-2.5.10-1.armhfp.rpm", 103_733_756),
        ("Clash.Verge-2.5.10-1.x86_64.rpm", 103_401_106),
        ("Clash.Verge_2.5.10_aarch64.app.tar.gz", 82_623_790),
        ("Clash.Verge_2.5.10_aarch64.dmg", 80_769_307),
        ("Clash.Verge_2.5.10_amd64.deb", 103_408_266),
        ("Clash.Verge_2.5.10_arm64-setup.exe", 53_759_493),
        (
            "Clash.Verge_2.5.10_arm64_fixed_webview2-setup.exe",
            232_404_200,
        ),
        ("Clash.Verge_2.5.10_armhf.deb", 103_730_238),
        ("Clash.Verge_2.5.10_x64-setup.exe", 60_045_702),
        ("Clash.Verge_2.5.10_x64.dmg", 86_532_364),
    ]);
    let chk = HashMap::new();

    let win_arm = analyze_release(
        &clash_raw,
        &chk,
        "clash-verge-rev",
        TargetHost::new(DetectedOs::Windows, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(
        recommended_name(&win_arm),
        "Clash.Verge_2.5.10_arm64-setup.exe"
    );
    assert_eq!(
        find_asset(&win_arm, "Clash.Verge-2.5.10-1.armhfp.rpm").arch,
        "armv7"
    );
    assert_eq!(
        find_asset(&win_arm, "Clash.Verge_2.5.10_armhf.deb").arch,
        "armv7"
    );

    let maccy_raw = mk_raw(&[("Maccy.app.zip", 5_288_775)]);
    let maccy = analyze_release(
        &maccy_raw,
        &chk,
        "Maccy",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(maccy.platforms, vec!["macos"]);
    assert_eq!(find_asset(&maccy, "Maccy.app.zip").os, "macos");

    // GitLab 链接体积未知 (size_bytes == 0) 在 AllowUnknownZero 门禁下放行，1..=min_bytes 占位仍拒绝
    let gitlab_raw = mk_raw(&[
        ("Inkscape-1.4-x86_64.AppImage", 0),
        ("Inkscape-1.4-stub.exe", 512),
    ]);
    let gitlab_res = analyze_release(
        &gitlab_raw,
        &chk,
        "inkscape",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::AllowUnknownZero,
    );
    assert_eq!(gitlab_res.assets.len(), 1);
    assert_eq!(
        recommended_name(&gitlab_res),
        "Inkscape-1.4-x86_64.AppImage"
    );
}

#[test]
fn eval_classify_asset_fields_msix_and_unknown() {
    let (kind, os, arch) = classify_asset_fields("App.Package_1.2.3_x64.msix");
    assert_eq!(kind, "setup_exe");
    assert_eq!(os, "windows");
    assert_eq!(arch, "x86_64");

    let (kind, os, arch) = classify_asset_fields("App.Bundle_1.2.3.msixbundle");
    assert_eq!(kind, "setup_exe");
    assert_eq!(os, "windows");
    assert_eq!(arch, "universal");

    for name in ["Fixture_1.0_x64.APPX", "Fixture_1.0_x64.APPXBUNDLE"] {
        assert_eq!(
            classify_asset_fields(name),
            ("setup_exe".into(), "windows".into(), "x86_64".into())
        );
    }
    let (kind, os, _) = classify_asset_fields("setup-x64.exe");
    assert_eq!(kind, "setup_exe");
    assert_eq!(os, "windows");

    let (kind, os, arch) = classify_asset_fields("app.unknown-ext");
    assert_eq!(kind, "other");
    assert_eq!(os, "all");
    assert_eq!(arch, "universal");
}

#[test]
fn regression_template_key_hyphenated_arch_and_pass_c() {
    assert_eq!(vocab::normalize_template_key("app-1.0-x86-64"), "app");
    assert_eq!(vocab::normalize_template_key("app-1.0-arm-64"), "app");
    assert_eq!(vocab::normalize_template_key("app-1.0-32-bit"), "app");
    assert_eq!(
        vocab::normalize_template_key("app-1.0-apple-silicon"),
        "app"
    );
    assert_eq!(
        vocab::normalize_template_key("localsend-1.19.0-linux-x86-64"),
        "localsend-linux"
    );

    let raw = mk_raw(&[
        ("MyApp-1.0.exe", 20_000_000),
        ("MyApp-1.0-arm-64.exe", 20_000_000),
    ]);
    let res = analyze_release(
        &raw,
        &HashMap::new(),
        "myapp",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(find_asset(&res, "MyApp-1.0.exe").arch, "x86_64");
    assert_eq!(find_asset(&res, "MyApp-1.0-arm-64.exe").arch, "aarch64");
    assert_eq!(recommended_name(&res), "MyApp-1.0.exe");
}

#[test]
fn regression_pass_b_never_promotes_source_tarball_via_mac_stem_or_tie() {
    let tied_raw = mk_raw(&[
        ("App-1.0.dmg", 30_000_000),
        ("App-1.0.exe", 20_000_000),
        ("App-1.0.tar.gz", 15_000_000),
    ]);
    let tied = analyze_release(
        &tied_raw,
        &HashMap::new(),
        "app",
        TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(tied.platforms, vec!["windows", "macos"]);
    assert!(tied.assets.iter().all(|a| a.name != "App-1.0.tar.gz"));

    let mac_raw = mk_raw(&[("app.dmg", 30_000_000), ("app.tar.gz", 15_000_000)]);
    let mac = analyze_release(
        &mac_raw,
        &HashMap::new(),
        "app",
        TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(mac.platforms, vec!["macos"]);
    assert!(mac.assets.iter().all(|a| a.name != "app.tar.gz"));
}

#[test]
fn regression_source_package_accepts_all_vocab_os_tokens() {
    for name in [
        "app-mac-arm64.tar.gz",
        "tool-win64.tar.gz",
        "app-apple-silicon.tar.gz",
        "tool-x86_64-msvc.tar.gz",
        "tool-x86_64-musl.tar.gz",
    ] {
        assert!(
            !is_source_package(name),
            "{name} should be a valid binary tarball"
        );
        assert!(
            is_valid_installer_asset(name, 20_000_000),
            "{name} should pass installer gate"
        );
    }
    assert!(is_source_package("lazygit_0.67.0_freebsd_x86_64.tar.gz"));
    assert!(is_source_package("app-1.0.tar.gz"));
}

#[test]
fn regression_blockmap_mac_yml_preserves_macos_platform_without_dmg() {
    let raw = mk_raw(&[
        ("latest-mac.yml", 512),
        ("CoolApp-1.0-x64.zip", 50_000_000),
        ("CoolApp-1.0-x64.zip.blockmap", 128_000),
    ]);
    let analyzed = analyze_release(
        &raw,
        &HashMap::new(),
        "coolapp",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(analyzed.platforms, vec!["macos"]);
    assert_eq!(find_asset(&analyzed, "CoolApp-1.0-x64.zip").os, "macos");

    let mut raw_models: Vec<yezi_model::models::ReleaseAsset> = raw
        .iter()
        .map(|r| yezi_model::models::ReleaseAsset {
            upstream_id: None,
            name: r.name.to_string(),
            download_url: r.download_url.to_string(),
            size_bytes: r.size_bytes,
            sha256: None,
            os: String::new(),
            arch: String::new(),
            kind: String::new(),
            recommended: false,
            actions: None,
        })
        .collect();
    let healed_plats = heal_release_assets_with_gate(
        &mut raw_models,
        "coolapp",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(healed_plats, vec!["macos"]);
    assert_eq!(raw_models.len(), 1);
    assert_eq!(raw_models[0].os, "macos");
    assert_eq!(
        platforms_from_assets_with_gate(&raw_models, SizeGate::Strict),
        vec!["macos"]
    );
    heal_release_assets_with_gate(
        &mut raw_models,
        "coolapp",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(raw_models[0].os, "macos");
    raw_models[0].name = "CoolApp-win-x64.zip".into();
    heal_release_assets_with_gate(
        &mut raw_models,
        "coolapp",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(raw_models[0].os, "windows");
}

#[test]
fn regression_gitlab_heal_cached_detail_preserves_zero_size_assets() {
    assert_eq!(
        size_gate_for_app("gitlab:inkscape/inkscape", None),
        SizeGate::AllowUnknownZero
    );
    assert_eq!(
        size_gate_for_app("custom/id", Some("gitlab")),
        SizeGate::AllowUnknownZero
    );
    assert_eq!(
        size_gate_for_app("owner/repo", Some("github")),
        SizeGate::Strict
    );

    let mut detail = yezi_model::models::AppDetail {
        release_target: None,
        release: None,
        core: yezi_model::models::AppCore {
            id: "gitlab:inkscape/inkscape".to_string(),
            name: "Inkscape".to_string(),
            description_en: None,
            owner: "inkscape".to_string(),
            repo: "inkscape".to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: String::new(),
            stars: 0,
            forks: 0,
            license: "GPL-2.0".to_string(),
            latest_version: "v1.4".to_string(),
            category: "graphics".to_string(),
            category_name: "Graphics".to_string(),
            is_verified: false,
            forge: Some("gitlab".to_string()),
            forge_host: Some("gitlab.com".to_string()),
            homepage: None,
            platforms: Vec::new(),
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
        changelog: String::new(),
        readme_markdown: String::new(),
        readme_variants: None,
        releases: vec![
            yezi_model::models::ReleaseAsset {
                upstream_id: None,
                name: "Inkscape-1.4-x86_64.AppImage".to_string(),
                download_url: "https://gitlab.com/inkscape/inkscape/-/releases/v1.4/downloads/Inkscape-1.4-x86_64.AppImage".to_string(),
                size_bytes: 0,
                sha256: None,
                os: String::new(),
                arch: String::new(),
                kind: String::new(),
                recommended: false,
                actions: None,
            },
            yezi_model::models::ReleaseAsset {
                upstream_id: None,
                name: "Inkscape-1.4-stub.exe".to_string(),
                download_url: "https://gitlab.com/inkscape/inkscape/-/releases/v1.4/downloads/Inkscape-1.4-stub.exe".to_string(),
                size_bytes: 512,
                sha256: None,
                os: String::new(),
                arch: String::new(),
                kind: String::new(),
                recommended: false,
                actions: None,
            },
        ],
        cached_at: None,
        is_stale: None,
        is_private: false,
    };

    let size_gate = size_gate_for_app(&detail.core.id, detail.core.forge.as_deref());
    let deduced = heal_release_assets_with_gate(
        &mut detail.releases,
        &detail.core.repo,
        TargetHost::current(),
        size_gate,
    );
    detail.core.platforms = deduced;
    assert_eq!(detail.releases.len(), 1);
    assert_eq!(detail.releases[0].name, "Inkscape-1.4-x86_64.AppImage");
    assert_eq!(detail.core.platforms, vec!["linux"]);
}

#[test]
fn setup_preference_respects_product_and_architecture() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    for (repo, expected, other) in [
        (
            "codex",
            "codex-x86_64-pc-windows-msvc.exe",
            "codex-windows-sandbox-setup-x86_64-pc-windows-msvc.exe",
        ),
        ("tool", "tool-x64.exe", "tool-arm64-setup.exe"),
        ("ipscan", "ipscan-3.12.2-setup.exe", "ipscan-3.12.2-win.exe"),
        (
            "brave-browser",
            "BraveBrowserStandaloneSetup.exe",
            "BraveOriginStandaloneSetup.exe",
        ),
        ("mockoon", "mockoon.9.12.0.appx", "mockoon.setup.9.12.0.exe"),
        (
            "veloren",
            "nightly-windows-x86_64-2025-09-13T21_02.zip",
            "nightly-windows-x86_64-2024-08-21T17_04.zip",
        ),
    ] {
        let raw = mk_raw(&[(other, 8_000_000), (expected, 8_000_000)]);
        let res = analyze_release(&raw, &HashMap::new(), repo, host, SizeGate::Strict);
        assert_eq!(recommended_name(&res), expected);
    }
}

#[test]
fn release_evidence_respects_target_and_build_boundaries() {
    let raw = mk_raw(&[
        ("podman-desktop-1.31.0-setup-arm64.exe", 10_000_000),
        ("podman-desktop-1.31.0-arm64.exe", 10_000_000),
        ("podman-desktop-1.31.0-airgap-arm64.exe", 10_000_000),
        ("podman-desktop-1.31.0-x64.exe", 10_000_000),
        ("podman-desktop-1.31.0-setup-x64.exe", 10_000_000),
    ]);
    let res = analyze_release(
        &raw,
        &HashMap::new(),
        "podman-desktop",
        TargetHost::new(DetectedOs::Windows, DetectedArch::Aarch64),
        SizeGate::Strict,
    );
    assert_eq!(
        recommended_name(&res),
        "podman-desktop-1.31.0-setup-arm64.exe"
    );
    assert_eq!(
        find_asset(&res, "podman-desktop-1.31.0-arm64.exe").kind,
        "portable_binary"
    );
    assert_eq!(
        find_asset(&res, "podman-desktop-1.31.0-airgap-arm64.exe").kind,
        "setup_exe"
    );
    for (name, kind) in [
        ("JoplinPortable.exe", "portable_binary"),
        ("FreeplanePortable-1.13.5.paf.exe", "setup_exe"),
        ("BraveBrowserStandaloneSetupArm64.exe", "setup_exe"),
        ("calibre-portable-installer-9.21.0.exe", "setup_exe"),
        ("App.exe", "setup_exe"),
    ] {
        assert_eq!(classify_asset_fields(name).0, kind, "{name}");
    }
}

#[test]
fn inferred_mac_zip_uses_the_final_platform_for_architecture() {
    for (token, cpu, incompatible) in [
        ("Intel", "x86_64", DetectedArch::Aarch64),
        ("Silicon", "aarch64", DetectedArch::X86_64),
        ("M1", "aarch64", DetectedArch::X86_64),
    ] {
        let host = TargetHost::new(DetectedOs::MacOS, incompatible);
        let zip = format!("Tool-{token}.zip");
        let dmg = format!("Tool-{token}.dmg");
        let raw = mk_raw(&[(&zip, 8_000_000), (&dmg, 8_000_000)]);
        let release = analyze_release(&raw, &HashMap::new(), "Tool", host, SizeGate::Strict);
        let mut cached = release.assets;
        for _ in 0..2 {
            assert_eq!(cached.len(), 2);
            for a in &cached {
                assert_eq!(
                    (a.os.as_str(), a.arch.as_str(), a.recommended),
                    ("macos", cpu, false),
                    "{}",
                    a.name
                );
            }
            heal_release_assets_with_gate(&mut cached, "Tool", host, SizeGate::Strict);
        }
    }
}

#[test]
fn archive_target_tokens_are_scoped_to_the_platform() {
    for (file, os, arch) in [
        ("scrcpy-winarm64-v5.2.zip", "windows", "aarch64"),
        (
            "mpv-v0.42.0-x86_64-w64-mingw32-full.zip",
            "windows",
            "x86_64",
        ),
        ("luanti_5.18.1_macos12.3_arm64.zip", "macos", "aarch64"),
        ("mpv-v0.42.0-macos-15-intel.zip", "macos", "x86_64"),
        ("mpv-v0.42.0-macos-15-arm.zip", "macos", "aarch64"),
        ("melonDS-1.1-ubuntu-x86_64.zip", "linux", "x86_64"),
        ("ComfyUI_windows_portable_intel.7z", "windows", "universal"),
    ] {
        let (_, got_os, got_arch) = classify_asset_fields(file);
        assert_eq!((got_os.as_str(), got_arch.as_str()), (os, arch), "{file}");
    }
    for name in [
        "Anx-Reader-ios-1.14.0-unsigned.zip",
        "warzone2100_web_wasm32_archive.zip",
        "devilutionx-xbox.zip",
        "OBS-Studio-33.0.3-Windows-x64-PDBs.zip",
        "AltTab.app.dSYM.zip",
    ] {
        assert!(!is_valid_installer_asset(name, 8_000_000), "{name}");
    }
}

#[test]
fn windows_uninstallers_are_not_install_candidates() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let raw = mk_raw(&[
        ("Tool-x64.exe", 8_000_000),
        ("Tool-x64-Uninstaller.exe", 8_000_000),
    ]);
    let res = analyze_release(&raw, &HashMap::new(), "Tool", host, SizeGate::Strict);
    assert_eq!(recommended_name(&res), "Tool-x64.exe");
    assert_eq!(res.assets.len(), 1);
    for name in [
        "Uninstall.exe",
        "unins000.exe",
        "Tool-uninst-x64.exe",
        "Tool-UninstallerArm64.exe",
    ] {
        assert!(!is_valid_installer_asset(name, 8_000_000), "{name}");
    }
    assert!(is_valid_installer_asset(
        "BCUninstaller_6.3.0_setup.exe",
        8_000_000
    ));
}

#[test]
fn windows_leading_installer_marker_pairs_only_the_same_build() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    for name in ["Setup-Tool-2.0-x64.exe", "Installer_Tool-2.0-x64.exe"] {
        let raw = mk_raw(&[
            (name, 8_000_000),
            ("Tool-2.0-x64.exe", 8_000_000),
            ("Tool-2.0-arm64.exe", 8_000_000),
        ]);
        let res = analyze_release(&raw, &HashMap::new(), "Tool", host, SizeGate::Strict);
        assert_eq!(find_asset(&res, "Tool-2.0-x64.exe").kind, "portable_binary");
        assert_eq!(find_asset(&res, "Tool-2.0-arm64.exe").kind, "setup_exe");
        assert_eq!(recommended_name(&res), name);
    }
}

#[test]
fn windows_installer_architecture_survives_attached_markers() {
    for (name, arch) in [
        ("ToolInstallerArm64.exe", "aarch64"),
        ("ToolInstallerArm64-2.0.exe", "aarch64"),
        ("ToolInstallerX64.exe", "x86_64"),
        ("ToolInstaller32.exe", "x86"),
        ("PatchyWindowsArm64Installer.exe", "aarch64"),
        ("PatchyWindowsArm64NoInstaller.zip", "aarch64"),
        ("PixiEditor-2.1.2.5-setup64-win.zip", "x86_64"),
    ] {
        assert_eq!(classify_asset_fields(name).2, arch, "{name}");
    }
    for (arch, expected) in [
        (DetectedArch::X86_64, "Tool.exe"),
        (DetectedArch::Aarch64, "ToolInstallerArm64.exe"),
    ] {
        let raw = mk_raw(&[
            ("Tool.exe", 8_000_000),
            ("ToolInstallerArm64.exe", 8_000_000),
        ]);
        let res = analyze_release(
            &raw,
            &HashMap::new(),
            "Tool",
            TargetHost::new(DetectedOs::Windows, arch),
            SizeGate::Strict,
        );
        assert_eq!(recommended_name(&res), expected);
    }
}

#[test]
fn windows_arm64_requires_confirmed_emulation_for_pixieditor_setup64() {
    let raw = mk_raw(&[
        ("PixiEditor-2.1.2.5-setup64-win.zip", 57_230_735),
        ("PixiEditor-2.1.2.5-setup-x64-win.exe", 57_808_639),
        ("PixiEditor.2.1.2.5.x64-win.zip", 77_157_765),
    ]);
    let arm = TargetHost::new(DetectedOs::Windows, DetectedArch::Aarch64);
    let result = analyze_release(&raw, &HashMap::new(), "PixiEditor", arm, SizeGate::Strict);
    assert!(result
        .assets
        .iter()
        .all(|a| !a.recommended && a.arch == "x86_64"));
    let compatible = arm.with_confirmed_guest(DetectedArch::X86_64);
    let picked =
        select_best_asset_for_repo_and_host(&result.assets, "PixiEditor", compatible).unwrap();
    assert_eq!(picked.name, "PixiEditor-2.1.2.5-setup-x64-win.exe");
}

#[test]
fn mixed_release_mac_zip_survives_losing_update_metadata() {
    let host = TargetHost::new(DetectedOs::MacOS, DetectedArch::X86_64);
    let zip = "Tool-2.0-x64.zip";
    let raw = mk_raw(&[
        (zip, 8_000_000),
        ("Tool-2.0-x64.zip.blockmap", 500),
        ("latest-mac.yml", 500),
        ("Tool-2.0-x64-setup.exe", 8_000_000),
    ]);
    let res = analyze_release(&raw, &HashMap::new(), "Tool", host, SizeGate::Strict);
    assert_eq!(recommended_name(&res), zip);
    assert_eq!(res.platforms, ["windows", "macos"]);
    let mut cached = res.assets;
    let names = raw
        .iter()
        .map(|a| (a.name.to_owned(), String::new()))
        .collect();
    assert!(!context::needs_raw_replay(&cached, &names));
    let mut stale = cached.clone();
    stale.iter_mut().find(|a| a.name == zip).unwrap().os = "windows".into();
    assert!(context::needs_raw_replay(&stale, &names));
    for _ in 0..2 {
        assert_eq!(
            platforms_from_assets_with_gate(&cached, SizeGate::Strict),
            res.platforms
        );
        assert_eq!(
            heal_release_assets_with_gate(&mut cached, "Tool", host, SizeGate::Strict),
            res.platforms
        );
        assert!(cached
            .iter()
            .any(|a| a.name == zip && a.os == "macos" && a.recommended));
    }
}

#[test]
fn windows_plain_exe_alongside_setup() {
    let raw = mk_raw(&[
        ("Argus_0.9.2_x64.exe", 63_700_000),
        ("Argus_0.9.2_arm64-setup.exe", 13_700_000),
        ("Argus_0.9.2_x64-setup.exe", 15_900_000),
        ("Argus_0.9.2_arm64.exe", 57_400_000),
    ]);
    for (arch, suffix) in [
        (DetectedArch::X86_64, "x64"),
        (DetectedArch::Aarch64, "arm64"),
    ] {
        let res = analyze_release(
            &raw,
            &HashMap::new(),
            "Argus",
            TargetHost::new(DetectedOs::Windows, arch),
            SizeGate::Strict,
        );
        let plain = format!("Argus_0.9.2_{suffix}.exe");
        let setup = format!("Argus_0.9.2_{suffix}-setup.exe");
        assert_eq!(find_asset(&res, &plain).kind, "portable_binary", "{plain}");
        assert_eq!(find_asset(&res, &setup).kind, "setup_exe");
        assert_eq!(recommended_name(&res), setup);

        let mut cached = res.assets.clone();
        cached.reverse();
        for asset in &mut cached {
            asset.kind = "setup_exe".into();
            asset.recommended = asset.name == plain;
        }
        heal_release_assets_with_gate(
            &mut cached,
            "Argus",
            TargetHost::new(DetectedOs::Windows, arch),
            SizeGate::Strict,
        );
        assert!(cached
            .iter()
            .any(|a| a.name == plain && a.kind == "portable_binary" && !a.recommended));
        assert!(cached
            .iter()
            .any(|a| a.name == setup && a.kind == "setup_exe" && a.recommended));
    }
}

#[test]
fn windows_exe_pair_requires_a_valid_installer_with_the_exact_build_stem() {
    let raw = mk_raw(&[
        ("Tool_2_x64.exe", 8_000_000),
        ("Tool_2_arm64-setup.exe", 8_000_000),
        ("Tool_1_x64-setup.exe", 8_000_000),
        ("Tool_2_x64-setup.exe", 1),
        ("Tool_2_x64-setup.exe.sig", 8_000_000),
        ("Tool_2_x64-helper-setup.exe", 8_000_000),
        ("Tool_2_x64Setup.exe", 8_000_000),
        ("Tool_2_x64-portable-websetup.exe", 8_000_000),
        ("Widget_2_x64.EXE", 8_000_000),
        ("widget_2_x64_Installer.exe", 8_000_000),
        ("widget_2_x64_Installer-setup.exe", 8_000_000),
    ]);
    let res = analyze_release(
        &raw,
        &HashMap::new(),
        "Tool",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(find_asset(&res, "Tool_2_x64.exe").kind, "setup_exe");
    assert_eq!(find_asset(&res, "Tool_2_x64Setup.exe").kind, "setup_exe");
    assert_eq!(
        find_asset(&res, "Tool_2_x64-portable-websetup.exe").kind,
        "setup_exe"
    );
    assert_eq!(find_asset(&res, "Widget_2_x64.EXE").kind, "portable_binary");
    assert_eq!(
        find_asset(&res, "widget_2_x64_Installer.exe").kind,
        "setup_exe"
    );
}

#[test]
fn windows_standalone_exe_disambiguation_across_stage1_and_stage2() {
    let raw = mk_raw(&[
        ("jbgit-windows-amd64.exe", 12_000_000),
        ("jbgit-setup-amd64.exe", 15_000_000),
        ("jbgit-linux-amd64", 11_000_000),
        ("jbgit-darwin-arm64", 11_000_000),
        ("tool-portable.exe", 8_000_000),
    ]);
    let res = analyze_release(
        &raw,
        &HashMap::new(),
        "jbgit",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(
        find_asset(&res, "jbgit-windows-amd64.exe").kind,
        "portable_binary"
    );
    assert_eq!(find_asset(&res, "jbgit-windows-amd64.exe").os, "windows");
    assert_eq!(find_asset(&res, "jbgit-setup-amd64.exe").kind, "setup_exe");
    assert_eq!(
        find_asset(&res, "tool-portable.exe").kind,
        "portable_binary"
    );
}

#[test]
fn lightweight_windows_setup_exe_above_configured_500kb_gate_is_detected() {
    let min_bytes = crate::installer_min_size_bytes();

    let raw = mk_raw(&[
        ("WinThumbsPreloader-1.0.1-setup.exe", min_bytes + 120 * 1024),
        ("boundary-stub-setup.exe", min_bytes),
    ]);
    let res = analyze_release(
        &raw,
        &HashMap::new(),
        "WinThumbsPreloader",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(res.platforms, vec!["windows"]);
    assert_eq!(res.assets.len(), 1);
    assert_eq!(res.assets[0].name, "WinThumbsPreloader-1.0.1-setup.exe");
    assert_eq!(res.assets[0].kind, "setup_exe");
    assert_eq!(res.assets[0].os, "windows");

    // 自定义门禁阈值边界校验（含 0 字节门禁仍拦截空包）
    assert!(!SizeGate::Strict.allows_with_min(256 * 1024, 256 * 1024));
    assert!(SizeGate::Strict.allows_with_min(256 * 1024 + 1, 256 * 1024));
    assert!(!SizeGate::Strict.allows_with_min(0, 0));
    assert!(SizeGate::Strict.allows_with_min(1, 0));
    assert!(SizeGate::AllowUnknownZero.allows_with_min(0, 256 * 1024));
    assert!(!SizeGate::AllowUnknownZero.allows_with_min(256 * 1024, 256 * 1024));
}

#[test]
fn manual_archives_survive_fresh_and_cached_details_without_becoming_installable() {
    let gate = SizeGate::Strict;
    let size = 8_000_000;
    let host = TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64);
    let only_signature = mk_raw(&[("Studio-linux-x64.tar.bz2.sig", size)]);
    let signature = analyze_release(&only_signature, &HashMap::new(), "Studio", host, gate);
    assert!(signature.assets.is_empty() && signature.platforms.is_empty());
    for name in [
        "Studio-linux-x64.7z",
        "Studio-Windows-x64.rar",
        "Studio-macos-arm64.tar.bz2",
    ] {
        for mixed in [false, true] {
            let mut files = vec![
                (name, size),
                ("Studio-src-linux-x64.7z", size),
                ("Studio-linux-x64-debug.rar", size),
                ("Studio-linux-x64.tar.bz2.sig", size),
                ("Studio-1.0.tar.bz2", size),
                ("Studio.unknown", size),
            ];
            if mixed {
                files.push(("Studio-linux-x64.AppImage", size));
            }
            let raw = mk_raw(&files);
            let digest = "a".repeat(64);
            let result = analyze_release(
                &raw,
                &HashMap::from([(name.into(), digest.clone())]),
                "Studio",
                host,
                gate,
            );
            let manual = find_asset(&result, name);
            assert_eq!(manual.kind, "other");
            assert_eq!(manual.sha256.as_ref(), Some(&digest));
            assert!(!manual.recommended);
            assert_eq!(result.assets.len(), 1 + usize::from(mixed));
            assert_eq!(result.platforms, if mixed { vec!["linux"] } else { vec![] });
            assert_eq!(
                platforms_and_valid_count(&result.assets, gate),
                (result.platforms.clone(), usize::from(mixed))
            );
            let mut cached = result.assets;
            for asset in &mut cached {
                asset.kind = "setup_exe".into();
                asset.recommended = true;
            }
            for _ in 0..2 {
                assert_eq!(
                    heal_release_assets_with_gate(&mut cached, "Studio", host, gate),
                    result.platforms
                );
                assert_eq!(cached.len(), 1 + usize::from(mixed));
                assert_eq!(
                    cached.iter().filter(|a| a.recommended).count(),
                    usize::from(mixed)
                );
                assert!(cached.iter().any(|a| a.name == name
                    && !a.recommended
                    && a.sha256.as_ref() == Some(&digest)));
            }
        }
    }
}

#[test]
fn automatic_choice_is_independent_of_release_order_and_breaks_ties_deterministically() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let run = |names: &[&str], repo: &str| {
        let check = |it: Vec<&str>| {
            let raw_files: Vec<_> = it.iter().map(|n| (*n, 8_000_000)).collect();
            let result = analyze_release(
                &mk_raw(&raw_files),
                &HashMap::new(),
                repo,
                host,
                SizeGate::Strict,
            );
            result
                .assets
                .iter()
                .find(|a| a.recommended)
                .map(|a| a.name.clone())
        };
        let a = check(names.to_vec());
        assert_eq!(a, check(names.iter().rev().copied().collect()));
        a
    };
    assert_eq!(
        run(
            &[
                "Studio-win-x64.msi",
                "Viewer-win-x64.msi",
                "Studio-canary-win-x64.msi"
            ],
            "studio"
        )
        .as_deref(),
        Some("Studio-win-x64.msi")
    );
    // Several products or equal variants still yield one default the user can change.
    assert_eq!(
        run(&["Viewer-win-x64.msi", "Editor-win-x64.msi"], "toolbox").as_deref(),
        Some("Editor-win-x64.msi")
    );
    assert_eq!(
        run(
            &["Studio-win-x64-en.msi", "Studio-win-x64-fr.msi"],
            "studio"
        )
        .as_deref(),
        Some("Studio-win-x64-en.msi")
    );
    assert_eq!(
        run(
            &["Studio-win-x64-portable.zip", "Studio-win-x64.zip"],
            "studio"
        )
        .as_deref(),
        Some("Studio-win-x64.zip")
    );
    assert!(run(&["Studio-win-arm64.msi"], "studio").is_none());
    assert!(run(&["Studio-win-x86.msi"], "studio").is_none());
    let raw = mk_raw(&[("Studio-win-x86.msi", 8_000_000)]);
    let known = analyze_release(
        &raw,
        &HashMap::new(),
        "studio",
        host.with_confirmed_guest(DetectedArch::X86),
        SizeGate::Strict,
    );
    assert!(known
        .assets
        .iter()
        .any(|asset| asset.recommended && asset.name == "Studio-win-x86.msi"));
    assert!(rank::same_build_line(
        "Studio-beta-v1.0-win-x64.zip",
        "Studio-beta-v2.0-win-x64.zip"
    ));
    assert!(!rank::same_build_line(
        "Studio-beta-v1.0-win-x64.zip",
        "Studio-win-x64.zip"
    ));
    assert!(!rank::same_build_line("Viewer-v1.0.msi", "Studio-v1.1.msi"));
    assert!(!rank::same_build_line(
        "Studio-1.0-win-x64.zip",
        "Studio-2.0-rc1-win-x64.zip"
    ));
    assert!(!rank::same_build_line(
        "Anacli-1.0-win-x64.zip",
        "Anacli-2.0-win-x64-cli.zip"
    ));
    // A version or target triple before the product suffix must not erase the suffix.
    assert_eq!(
        run(
            &["Studio-2.0-win-x64-cli.msi", "Studio-2.0-win-x64.zip"],
            "studio"
        )
        .as_deref(),
        Some("Studio-2.0-win-x64.zip")
    );
    assert!(!rank::same_build_line(
        "Studio-1.0-win-x64.zip",
        "Studio-2.0-cli-win-x64.zip"
    ));
    assert!(rank::same_build_line(
        "Studio-cli-1.0-win-x64.zip",
        "Studio-2.0-cli-win-x64.zip"
    ));
    assert!(!rank::same_build_line(
        "Studio-1.0-win-x64.zip",
        "Studio-2.0-rc.1-win-x64.zip"
    ));
}

#[test]
fn automatic_linux_abi_preference_requires_runtime_evidence_and_preserves_static_fallback() {
    use rank::{
        select_for_runtime,
        LinuxRuntime::{Glibc, Musl},
    };
    for arch in [DetectedArch::X86_64, DetectedArch::Aarch64] {
        let host = TargetHost::new(DetectedOs::Linux, arch);
        let names = ["gnu", "musl", "musl-static"]
            .map(|runtime| format!("Studio-2.0-linux-{}-{runtime}.tar.gz", arch.as_str()));
        let raw = mk_raw(&[
            (&names[0], 8_000_000),
            (&names[1], 8_000_000),
            (&names[2], 8_000_000),
        ]);
        let mut assets =
            analyze_release(&raw, &HashMap::new(), "Studio", host, SizeGate::Strict).assets;
        assert_eq!(assets.len(), 3);
        for _ in 0..2 {
            for (runtime, index) in [(Glibc, 0), (Musl, 1)] {
                let picked = select_for_runtime(&assets, "Studio", host, Some(runtime)).unwrap();
                assert_eq!(picked.name, names[index]);
                let remaining: Vec<_> = assets
                    .iter()
                    .filter(|a| a.name != names[index])
                    .cloned()
                    .collect();
                assert_eq!(
                    select_for_runtime(&remaining, "Studio", host, Some(runtime))
                        .unwrap()
                        .name,
                    names[2]
                );
            }
            // Without runtime evidence the shorter, unqualified name wins in either order.
            assert_eq!(
                select_for_runtime(&assets, "Studio", host, None)
                    .unwrap()
                    .name,
                names[0]
            );
            assets.reverse();
        }
    }
}

#[test]
fn native_universal_and_confirmed_guest_order_across_desktop_host_facts() {
    use DetectedArch::{Aarch64, X86, X86_64};
    use DetectedOs::{Linux, MacOS, Windows};
    for (os, arch, guest) in [
        (Windows, X86, None),
        (Windows, X86_64, Some(X86)),
        (Windows, Aarch64, Some(X86_64)),
        (Windows, Aarch64, Some(X86)),
        (MacOS, X86_64, None),
        (MacOS, Aarch64, Some(X86_64)),
        (Linux, X86_64, None),
        (Linux, Aarch64, None),
    ] {
        let host = TargetHost::new(os, arch);
        let confirmed = guest.map_or(host, |guest| host.with_confirmed_guest(guest));
        let make = |cpu| {
            let name = format!("studio-2.0-{}-{cpu}.zip", os.as_str());
            let data = [(name.as_str(), 8_000_000)];
            let mut release = analyze_release(
                &mk_raw(&data),
                &HashMap::new(),
                "studio",
                host,
                SizeGate::Strict,
            );
            release.assets.pop().unwrap()
        };
        let native = make(arch.as_str());
        let universal = make("universal");
        let incompatible = make("riscv64");
        let unknown = make("mystery");
        let choose = |items: &[yezi_model::models::ReleaseAsset], host| {
            select_best_asset_for_repo_and_host(items, "studio", host).map(|a| a.name.clone())
        };
        assert_eq!(
            choose(&[universal.clone(), native.clone()], confirmed).as_deref(),
            Some(native.name.as_str())
        );
        assert_eq!(
            choose(&[incompatible.clone(), universal.clone()], confirmed).as_deref(),
            Some(universal.name.as_str())
        );
        assert!(choose(&[incompatible], confirmed).is_none());
        // A sole unlabelled archive can be inspected, never preferred over a named universal distribution.
        assert_eq!(
            choose(&[unknown.clone(), universal.clone()], confirmed).as_deref(),
            Some(universal.name.as_str())
        );
        assert_eq!(
            choose(std::slice::from_ref(&unknown), confirmed).as_deref(),
            Some(unknown.name.as_str())
        );
        if let Some(guest) = guest {
            let guest = make(guest.as_str());
            assert!(choose(std::slice::from_ref(&guest), host).is_none());
            assert_eq!(
                choose(std::slice::from_ref(&guest), confirmed).as_deref(),
                Some(guest.name.as_str())
            );
            assert_eq!(
                choose(&[guest, universal.clone()], confirmed).as_deref(),
                Some(universal.name.as_str())
            );
        }
    }
}

#[test]
fn split_cumora_and_rustdesk_control_rank_uploaded_builds_only() {
    let windows = "Cumora-Setup-0.21.1.exe";
    let mac = "Cumora-0.21.1-arm64.dmg";
    let appimage = "Cumora-0.21.1.AppImage";
    let deb = "cumora_0.21.1_amd64.deb";
    let builds = [windows, mac, appimage, deb];
    let items = [
        windows,
        mac,
        appimage,
        deb,
        "Cumora-Setup-0.21.1.exe.blockmap",
        "latest-linux.yml",
        "Cumora-source.zip",
        "Cumora-Setup-0.21.1.exe.sig",
    ]
    .map(|name| (name, 20_000_000));
    for (os, arch) in [
        (DetectedOs::Windows, DetectedArch::X86_64),
        (DetectedOs::MacOS, DetectedArch::Aarch64),
        (DetectedOs::Linux, DetectedArch::X86_64),
    ] {
        let analyzed = analyze_release(
            &mk_raw(&items),
            &HashMap::new(),
            "cumora",
            TargetHost::new(os, arch),
            SizeGate::Strict,
        );
        assert_eq!(analyzed.assets.len(), builds.len(), "{:?}", analyzed.assets);
        for name in builds {
            find_asset(&analyzed, name);
        }
        match os {
            DetectedOs::Windows => assert_eq!(recommended_name(&analyzed), windows),
            DetectedOs::MacOS => assert_eq!(recommended_name(&analyzed), mac),
            _ => assert!([appimage, deb].contains(&recommended_name(&analyzed))),
        }
    }
    let name = "rustdesk-1.5.5-x86_64.exe";
    let control = analyze_release(
        &mk_raw(&[(name, 20_000_000)]),
        &HashMap::new(),
        "rustdesk",
        TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        SizeGate::Strict,
    );
    assert_eq!(recommended_name(&control), name);
}
