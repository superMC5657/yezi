use crate::models::ReleaseAsset;

pub use yezi_model::{clean_catalog_platforms, resolve_platforms_catalog_first};

/// 一步完成：先查收录库平台（非空即用），为空或未收录时按指定体积门禁从 Release 资产推导。
pub fn platforms_with_catalog_priority_and_gate(
    releases: &[ReleaseAsset],
    catalog_platforms: Option<&[String]>,
    size_gate: crate::release_assets::SizeGate,
) -> Vec<String> {
    catalog_platforms
        .and_then(clean_catalog_platforms)
        .unwrap_or_else(|| {
            crate::release_assets::platforms_from_assets_with_gate(releases, size_gate)
        })
}

/// 清理并重排缓存详情中的安装包、平台与收录精校元数据。
pub fn heal_cached_detail(
    detail: &mut crate::models::AppDetail,
    catalog_item: Option<&crate::github::models::CatalogItem>,
) {
    if !detail.releases.is_empty() {
        let repo = detail.core.repo.clone();
        let size_gate =
            crate::release_assets::size_gate_for_app(&detail.core.id, detail.core.forge.as_deref());
        let deduced = crate::release_assets::heal_release_assets_with_gate(
            &mut detail.releases,
            &repo,
            crate::release_assets::TargetHost::current(),
            size_gate,
        );
        detail.core.platforms =
            resolve_platforms_catalog_first(deduced, catalog_item.map(|i| i.platforms.as_slice()));
    } else if let Some(clean) = catalog_item.and_then(|i| clean_catalog_platforms(&i.platforms)) {
        detail.core.platforms = clean;
    }
    if let Some(item) = catalog_item {
        item.overlay_detail_core(&mut detail.core);
        if let Some(record) = &detail.release {
            detail.core.released_at.clone_from(&record.date);
            if matches!(
                record.status,
                crate::models::ReleaseStatus::Empty | crate::models::ReleaseStatus::Unavailable
            ) {
                detail.core.latest_version.clear();
            }
        } else if detail.is_stale == Some(true)
            && detail.core.latest_version.trim() != item.default_version.trim()
        {
            detail.core.released_at = None;
        }
    }
}

/// GitHub 原始资产 → 收录库平台优先（保持收录库原序），空时传入完整原始资产列表做上下文 deduce（lite 通道 SSOT）。
/// 空推导明确返回空向量，不做任何兜底；推导分支排序 ORDER 复用 `sort_platforms`。
pub(crate) fn lite_platforms_for_github_assets(
    assets: &[crate::github::models::GitHubAssetResponse],
    catalog_platforms: Option<&[String]>,
) -> Vec<String> {
    if let Some(clean) = catalog_platforms.and_then(clean_catalog_platforms) {
        return clean;
    }
    let raw = crate::release_assets::RawAsset::from_github_assets(assets);
    crate::release_assets::platforms_from_raw_assets(&raw, crate::release_assets::SizeGate::Strict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release_assets::{
        checksum_asset_platform_eligible_for, is_checksum_manifest_asset, is_valid_installer_asset,
        platforms_from_assets_with_gate, SizeGate,
    };

    fn strict_platforms(assets: &[ReleaseAsset]) -> Vec<String> {
        platforms_from_assets_with_gate(assets, SizeGate::Strict)
    }

    #[test]
    fn test_is_valid_installer_asset_filters() {
        let min_bytes = crate::config::ProjectConfig::default()
            .limits
            .installer_min_size_bytes();
        // 1. <= 配置门禁占位包与小文件被过滤，超过门禁安装包放行
        assert!(!is_valid_installer_asset("app-setup.exe", min_bytes));
        if min_bytes > 0 {
            assert!(!is_valid_installer_asset("app-setup.exe", min_bytes - 1));
            assert!(!is_valid_installer_asset("app.deb", min_bytes.min(1024)));
        }
        assert!(is_valid_installer_asset(
            "WinThumbsPreloader-1.0.1-setup.exe",
            min_bytes + 120 * 1024
        ));

        // 2. 校验和、签名、元数据被过滤
        assert!(!is_valid_installer_asset("app.exe.sha256", 5_000_000));
        assert!(!is_valid_installer_asset("app.sig", 5_000_000));
        assert!(!is_valid_installer_asset("app.asc", 5_000_000));
        assert!(!is_valid_installer_asset("release-notes.txt", 5_000_000));
        assert!(!is_valid_installer_asset("SHA256SUMS", 5_000_000));
        assert!(!is_valid_installer_asset("checksums.txt", 5_000_000));

        // 3. 源码包不可作为安装包
        assert!(!is_valid_installer_asset("app-1.0.tar.gz", 25_000_000));
        assert!(!is_valid_installer_asset("source.tar.gz", 25_000_000));
        assert!(!is_valid_installer_asset("sources.tar.xz", 25_000_000));
        assert!(!is_valid_installer_asset("app-source.zip", 25_000_000));
        assert!(!is_valid_installer_asset("app-src.zip", 25_000_000));
        assert!(!is_valid_installer_asset("src.zip", 25_000_000));
        // 3b. 二进制 tarball 放行，源码标记 tarball 继续过滤
        assert!(is_valid_installer_asset(
            "pi-darwin-arm64.tar.gz",
            25_000_000
        ));
        assert!(is_valid_installer_asset("pi-linux-x64.tar.gz", 25_000_000));
        assert!(!is_valid_installer_asset(
            "pi-1.0.2-source.tar.gz",
            25_000_000
        ));

        // 4. 认可的主流二进制安装包
        assert!(is_valid_installer_asset(
            "RustDesk-1.2.6-Setup.exe",
            20_000_000
        ));
        assert!(is_valid_installer_asset("vlc-3.0.21-win64.msi", 40_000_000));
        assert!(is_valid_installer_asset("app.msix", 30_000_000));
        assert!(is_valid_installer_asset("KeePassXC-2.7.9.dmg", 50_000_000));
        assert!(is_valid_installer_asset("Wireshark-4.2.4.pkg", 60_000_000));
        assert!(is_valid_installer_asset(
            "LocalSend-1.15.2.AppImage",
            35_000_000
        ));
        assert!(is_valid_installer_asset(
            "obs-studio_30.1.2_amd64.deb",
            70_000_000
        ));
        assert!(is_valid_installer_asset("rustdesk-1.2.6.rpm", 30_000_000));
        assert!(is_valid_installer_asset("app-release.apk", 15_000_000));
        assert!(is_valid_installer_asset("app-windows-x64.zip", 15_000_000));
        assert!(is_valid_installer_asset(
            "pi-windows-x64.tar.gz",
            15_000_000
        ));
        assert!(is_valid_installer_asset("pi-linux-x64.tar.xz", 15_000_000));
    }

    #[test]
    fn test_platforms_from_assets_empty_on_source_and_invalid() {
        fn make_asset(name: &str, size_bytes: u64) -> ReleaseAsset {
            ReleaseAsset {
                upstream_id: None,
                name: name.to_string(),
                download_url: "https://example.com/download".to_string(),
                size_bytes,
                sha256: None,
                os: String::new(),
                arch: String::new(),
                kind: String::new(),
                recommended: false,
                actions: None,
            }
        }

        // 纯源码包：platforms 必须置空
        let source_only = vec![
            make_asset("app-1.0.tar.gz", 20_000_000),
            make_asset("app-source.zip", 15_000_000),
        ];
        assert!(strict_platforms(&source_only).is_empty());

        // 纯校验和与文档：platforms 必须置空
        let docs_only = vec![
            make_asset("checksums.txt", 5_000_000),
            make_asset("app.sig", 2_000_000),
        ];
        assert!(strict_platforms(&docs_only).is_empty());

        let min_bytes = crate::config::ProjectConfig::default()
            .limits
            .installer_min_size_bytes();
        // 占位包 (<= 配置门禁)：platforms 必须置空
        let stub_only = vec![make_asset("app-setup.exe", min_bytes)];
        assert!(strict_platforms(&stub_only).is_empty());

        // 超过配置门禁的轻量 Windows 安装包正确推导为 windows
        let lightweight_win = vec![make_asset(
            "WinThumbsPreloader-1.0.1-setup.exe",
            min_bytes + 120 * 1024,
        )];
        assert_eq!(
            strict_platforms(&lightweight_win),
            vec!["windows".to_string()]
        );

        // 空资产列表：platforms 必须置空
        assert!(strict_platforms(&[]).is_empty());
    }

    #[test]
    fn test_platforms_from_assets_derives_valid_platforms() {
        fn make_asset(name: &str, size_bytes: u64) -> ReleaseAsset {
            ReleaseAsset {
                upstream_id: None,
                name: name.to_string(),
                download_url: "https://example.com/download".to_string(),
                size_bytes,
                sha256: None,
                os: String::new(),
                arch: String::new(),
                kind: String::new(),
                recommended: false,
                actions: None,
            }
        }

        let min_bytes = crate::config::ProjectConfig::default()
            .limits
            .installer_min_size_bytes();
        let mixed = vec![
            make_asset("app-setup.exe", 20_000_000),
            make_asset("app_amd64.deb", 25_000_000),
            make_asset("app.dmg", 30_000_000),
            make_asset("app.tar.gz", 15_000_000), // 源码包，被过滤
            make_asset("app.sig", 5_000),         // 签名，被过滤
            make_asset("stub.exe", min_bytes),    // <= 配置门禁，被过滤
        ];

        let plats = strict_platforms(&mixed);
        assert_eq!(
            plats,
            vec![
                "windows".to_string(),
                "macos".to_string(),
                "linux".to_string()
            ]
        );

        // macOS .app.zip (bad case: Maccy.app.zip) must derive ["macos"], never ["windows"]
        let maccy_assets = vec![make_asset("Maccy.app.zip", 5_288_775)];
        assert_eq!(strict_platforms(&maccy_assets), vec!["macos".to_string()]);

        // .app.tar.gz is a binary bundle archive, not a source tarball
        assert!(is_valid_installer_asset("Maccy.app.tar.gz", 5_288_775));

        // 无后缀 Unix 单文件二进制放行并正确推导 linux / macos 平台，文档/占位包/Windows 无后缀仍过滤
        let bare_unix = vec![
            make_asset("herdr-linux-aarch64", 26_600_000),
            make_asset("herdr-linux-x86_64", 28_900_000),
            make_asset("herdr-macos-aarch64", 21_500_000),
            make_asset("herdr-macos-x86_64", 23_200_000),
            make_asset("README-linux", 2_000_000),
            make_asset("herdr-windows-x86_64", 25_000_000),
            make_asset("tiny-linux-x86_64", min_bytes),
        ];
        assert_eq!(
            strict_platforms(&bare_unix),
            vec!["macos".to_string(), "linux".to_string()]
        );
        assert!(!is_valid_installer_asset("README-linux", 2_000_000));
        assert!(!is_valid_installer_asset(
            "herdr-windows-x86_64",
            25_000_000
        ));
    }

    #[test]
    fn test_checksum_platform_filter_respects_runtime_os_and_arch() {
        // 通用聚合清单在所有平台/架构均放行
        for (os, arch) in [
            ("windows", "x86_64"),
            ("windows", "aarch64"),
            ("macos", "aarch64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
        ] {
            assert!(
                checksum_asset_platform_eligible_for("checksums-sha256.txt", os, arch).0,
                "generic checksums must pass on {os}/{arch}"
            );
            assert!(
                checksum_asset_platform_eligible_for("sha256sums", os, arch).0,
                "SHA256SUMS must pass on {os}/{arch}"
            );
        }

        // Windows x86_64：放行 Windows/x86 资产，拒绝 linux/darwin（含 .zip!）/arm64
        assert!(
            checksum_asset_platform_eligible_for(
                "rustdesk-1.2.6-windows-msi.sha256",
                "windows",
                "x86_64"
            )
            .0
        );
        assert!(
            !checksum_asset_platform_eligible_for("app-darwin.zip.sha256", "windows", "x86_64").0,
            "darwin .zip checksum must NOT match Windows"
        );
        assert!(
            !checksum_asset_platform_eligible_for(
                "freecad-linux-aarch64.sha256",
                "windows",
                "x86_64"
            )
            .0
        );
        assert!(
            !checksum_asset_platform_eligible_for(
                "app-1.0-linux.tar.gz.sha256",
                "windows",
                "x86_64"
            )
            .0
        );

        // macOS arm64：放行 macOS/darwin arm64 与 universal，拒绝 Windows/Linux/x86_64
        assert!(
            checksum_asset_platform_eligible_for("app-darwin-arm64.zip.sha256", "macos", "aarch64")
                .0
        );
        assert!(
            checksum_asset_platform_eligible_for("app-universal.dmg.sha256", "macos", "aarch64").0
        );
        assert!(
            !checksum_asset_platform_eligible_for("app-win-x64.msi.sha256", "macos", "aarch64").0
        );
        assert!(
            !checksum_asset_platform_eligible_for("app-darwin-x64.dmg.sha256", "macos", "aarch64")
                .0
        );

        // Linux aarch64：放行 linux-aarch64，拒绝 linux-x64 与 Windows
        assert!(
            checksum_asset_platform_eligible_for(
                "freecad-linux-aarch64.sha256",
                "linux",
                "aarch64"
            )
            .0
        );
        assert!(
            !checksum_asset_platform_eligible_for(
                "freecad-linux-aarch64.sha256",
                "linux",
                "x86_64"
            )
            .0
        );
        assert!(
            checksum_asset_platform_eligible_for("app-1.0-linux.tar.gz.sha256", "linux", "x86_64")
                .0
        );
    }

    #[test]
    fn test_is_checksum_manifest_asset_excludes_binaries_archives_and_sigs() {
        for ok in [
            "sha256sums",
            "checksums.txt",
            "checksums-sha256.txt",
            "app-win.msi.sha256",
            "app-macos.dmg.sha256sum",
            "app-linux.appimage.sha256.txt",
        ] {
            assert!(is_checksum_manifest_asset(ok), "{ok} should be accepted");
        }
        for bad in [
            "sha256sum-win.exe",
            "checksum-cli.zip",
            "sha256-tool-linux.tar.gz",
            "checksums.txt.asc",
            "sha256sums.sig",
            "checksums.txt.gpg",
            "sha512sums",
            "md5sums.txt",
            "checksums.json",
            "app-win.msi",
        ] {
            assert!(!is_checksum_manifest_asset(bad), "{bad} must be rejected");
        }
    }

    #[test]
    fn test_platforms_with_catalog_priority_prefers_nonempty_catalog_and_falls_back_when_empty() {
        let releases = vec![ReleaseAsset {
            upstream_id: None,
            name: "app-setup.exe".to_string(),
            download_url: "https://example.com/app-setup.exe".to_string(),
            size_bytes: 20_000_000,
            sha256: None,
            os: String::new(),
            arch: String::new(),
            kind: String::new(),
            recommended: false,
            actions: None,
        }];

        // 收录库非空时优先取收录库（保留 android / ios / macos 等）
        let curated = vec![
            "windows".to_string(),
            "macos".to_string(),
            "android".to_string(),
            "ios".to_string(),
        ];
        assert_eq!(
            platforms_with_catalog_priority_and_gate(&releases, Some(&curated), SizeGate::Strict),
            curated
        );

        // 收录库仅含 ios 且无 release 二进制时，仍保留收录库的 ios
        let ios_only = vec!["ios".to_string()];
        assert_eq!(
            platforms_with_catalog_priority_and_gate(&[], Some(&ios_only), SizeGate::Strict),
            ios_only
        );

        // 收录库为空 [] 时回退 Release 推导
        assert_eq!(
            platforms_with_catalog_priority_and_gate(&releases, Some(&[]), SizeGate::Strict),
            vec!["windows".to_string()]
        );

        // 未收录（None）走 Release 推导
        assert_eq!(
            platforms_with_catalog_priority_and_gate(&releases, None, SizeGate::Strict),
            vec!["windows".to_string()]
        );
    }
}
