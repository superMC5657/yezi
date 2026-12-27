use super::*;
use yezi_model::CatalogItem;

const TEST_ICON_BG_VLC: &str = "#ff8800";
const TEST_ICON_BG_OBS: &str = "#302e31";

/// 在当前目录创建临时测试目录。
fn temp_test_dir(prefix: &str) -> tempfile::TempDir {
    let parent = std::env::current_dir().expect("current_dir for temp_test_dir");
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(parent)
        .expect("temp_test_dir")
}

pub(super) fn load_test_catalog() -> Vec<CatalogItem> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/data/catalog.json");
    let raw = std::fs::read(path).expect("read catalog seed");
    serde_json::from_slice(&raw).expect("parse catalog seed")
}

fn create_mock_catalog() -> Vec<CatalogItem> {
    vec![
        CatalogItem {
            release_repo: None,
            id: "videolan/vlc".to_string(),
            name: "VLC Media Player".to_string(),
            owner: "videolan".to_string(),
            repo: "vlc".to_string(),
            icon: "vlc.svg".to_string(),
            icon_bg: TEST_ICON_BG_VLC.to_string(),
            description: "开源全能媒体播放器".to_string(),
            description_en: Some("Open source multimedia player".to_string()),
            category: "multimedia".to_string(),
            category_name: "影音视听".to_string(),
            aliases: vec!["vlc".to_string(), "videolan".to_string()],
            alternatives: Vec::new(),
            default_version: "v3.0.21".to_string(),
            added_at: None,
            released_at: None,
            license: "GPL-2.0".to_string(),
            stars: 45000,
            forks: 7000,
            is_verified: true,
            homepage: None,
            identifiers: std::collections::HashMap::from([
                ("windows".to_string(), vec!["vlc.exe".to_string()]),
                ("linux".to_string(), vec!["vlc".to_string()]),
            ]),
            install_dirs: vec!["VideoLAN\\VLC".to_string(), "VLC".to_string()],
            search_subdirs: vec![],
            publishers: vec!["VideoLAN".to_string()],
            platforms: vec![
                "windows".to_string(),
                "macos".to_string(),
                "linux".to_string(),
            ],
        },
        CatalogItem {
            release_repo: None,
            id: "obsproject/obs-studio".to_string(),
            name: "OBS Studio".to_string(),
            owner: "obsproject".to_string(),
            repo: "obs-studio".to_string(),
            icon: "obs.svg".to_string(),
            icon_bg: TEST_ICON_BG_OBS.to_string(),
            description: "开源直播与录屏工具".to_string(),
            description_en: Some(
                "Open source software for video recording and live streaming".to_string(),
            ),
            category: "multimedia".to_string(),
            category_name: "影音视听".to_string(),
            aliases: vec!["obs".to_string(), "bilibili".to_string()],
            alternatives: Vec::new(),
            default_version: "v31.0.1".to_string(),
            added_at: None,
            released_at: None,
            license: "GPL-2.0".to_string(),
            stars: 62000,
            forks: 11000,
            is_verified: true,
            homepage: None,
            identifiers: std::collections::HashMap::from([
                (
                    "windows".to_string(),
                    vec!["obs64.exe".to_string(), "obs.exe".to_string()],
                ),
                ("linux".to_string(), vec!["obs".to_string()]),
            ]),
            install_dirs: vec!["obs-studio".to_string()],
            search_subdirs: vec!["bin/64bit".to_string(), "bin".to_string()],
            publishers: vec!["OBS Project".to_string()],
            platforms: vec![
                "windows".to_string(),
                "macos".to_string(),
                "linux".to_string(),
            ],
        },
    ]
}

#[test]
fn test_match_apps_high_confidence() {
    let catalog = create_mock_catalog();
    let scanned = vec![
        ScannedRawApp {
            display_name: "VLC media player 3.0.21".to_string(),
            display_version: "3.0.21".to_string(),
            publisher: Some("VideoLAN".to_string()),
            install_location: Some(r"C:\Program Files\VideoLAN\VLC".to_string()),
            display_icon: Some(r"C:\Program Files\VideoLAN\VLC\vlc.exe,0".to_string()),
            uninstall_string: Some(r"C:\Program Files\VideoLAN\VLC\uninstall.exe".to_string()),
            installed_at: None,
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "OBS Studio".to_string(),
            display_version: "31.0.1".to_string(),
            publisher: Some("OBS Project".to_string()),
            install_location: Some(r"C:\Program Files\obs-studio".to_string()),
            display_icon: None,
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
    ];

    let results = AppScanner::match_apps(&scanned, &catalog);
    assert_eq!(results.len(), 2);

    let vlc_match = results
        .iter()
        .find(|r| r.catalog_id == "videolan/vlc")
        .unwrap();
    assert!(vlc_match.confidence >= 0.70);
    assert_eq!(vlc_match.confidence_tier, ConfidenceTier::High);

    let obs_match = results
        .iter()
        .find(|r| r.catalog_id == "obsproject/obs-studio")
        .unwrap();
    assert!(obs_match.confidence >= 0.70);
    assert_eq!(obs_match.confidence_tier, ConfidenceTier::High);
}

#[test]
fn test_match_apps_unrelated_filtered() {
    let catalog = create_mock_catalog();
    let scanned = vec![ScannedRawApp {
        display_name: "Some Proprietary Tool 1.0".to_string(),
        display_version: "1.0.0".to_string(),
        publisher: Some("Unknown Corp".to_string()),
        install_location: None,
        display_icon: None,
        uninstall_string: None,
        installed_at: None,
        ..Default::default()
    }];

    let results = AppScanner::match_apps(&scanned, &catalog);
    assert_eq!(results.len(), 0);
}

#[test]
fn test_clean_display_icon() {
    let p1 = AppScanner::clean_display_icon(r#""C:\Program Files\VideoLAN\VLC\vlc.exe",0"#);
    assert_eq!(
        p1,
        Some(std::path::PathBuf::from(
            r#"C:\Program Files\VideoLAN\VLC\vlc.exe"#
        ))
    );

    let p2 = AppScanner::clean_display_icon(r#"C:\Program Files\App\app.exe,-1"#);
    assert_eq!(
        p2,
        Some(std::path::PathBuf::from(r#"C:\Program Files\App\app.exe"#))
    );

    let p3 = AppScanner::clean_display_icon(r#""C:\App\app.exe""#);
    assert_eq!(p3, Some(std::path::PathBuf::from(r#"C:\App\app.exe"#)));

    let p4 = AppScanner::clean_display_icon(r#"C:\App\not_an_exe.dll"#);
    assert_eq!(p4, None);
}

#[test]
fn test_match_expanded_apps_from_catalog() {
    let catalog = load_test_catalog();
    let scanned = vec![
        ScannedRawApp {
            display_name: "qBittorrent".to_string(),
            display_version: "5.0.3.10".to_string(),
            publisher: Some("The qBittorrent project".to_string()),
            install_location: None,
            display_icon: Some(r#""E:\Program Files\qBittorrent\qbittorrent.exe",0"#.to_string()),
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "Motrix 1.8.19".to_string(),
            display_version: "1.8.19".to_string(),
            publisher: Some("Dr_rOot".to_string()),
            install_location: None,
            display_icon: Some(r#"E:\Program Files\Motrix\Motrix.exe,0"#.to_string()),
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "Playnite".to_string(),
            display_version: "10.37".to_string(),
            publisher: Some("Josef Nemec".to_string()),
            install_location: Some(r#"C:\Users\user\AppData\Local\Playnite\"#.to_string()),
            display_icon: Some(
                r#"C:\Users\user\AppData\Local\Playnite\Playnite.DesktopApp.exe"#.to_string(),
            ),
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "Telegram Desktop".to_string(),
            display_version: "6.9.3".to_string(),
            publisher: Some("Telegram FZ-LLC".to_string()),
            install_location: Some(r#"E:\Program Files\Telegram Desktop\"#.to_string()),
            display_icon: Some(r#"E:\Program Files\Telegram Desktop\Telegram.exe"#.to_string()),
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
    ];

    let results = AppScanner::match_apps(&scanned, &catalog);
    assert_eq!(results.len(), 4);
    assert!(results
        .iter()
        .any(|r| r.catalog_id == "qbittorrent/qbittorrent"));
    assert!(results.iter().any(|r| r.catalog_id == "agalwood/motrix"));
    assert!(results
        .iter()
        .any(|r| r.catalog_id == "josefnemec/playnite"));
    assert!(results
        .iter()
        .any(|r| r.catalog_id == "telegramdesktop/tdesktop"));
}

#[test]
fn test_is_installer_or_cache_path() {
    assert!(AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\App\unins000.exe")
    ));
    assert!(AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\App\setup.exe")
    ));
    assert!(AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Package Cache\app.exe")
    ));
    assert!(AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Temp\app.exe")
    ));
    assert!(AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Windows\Installer\{GUID}\app.exe")
    ));
    for aux in [
        "Update.exe",
        "crashpad_handler.exe",
        "elevate.exe",
        "foo-setup.exe",
    ] {
        assert!(
            AppScanner::is_installer_or_cache_path(&std::path::Path::new(r"C:\App").join(aux)),
            "{aux}"
        );
    }

    assert!(!AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Program Files\VLC\vlc.exe")
    ));
    assert!(!AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Programs\Tool\tool.exe")
    ));
    // 只含 temp 子串的路径段不算缓存目录
    assert!(!AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Users\tempuser\AppData\Local\Programs\Motrix\Motrix.exe")
    ));
    assert!(!AppScanner::is_installer_or_cache_path(
        std::path::Path::new(r"C:\Program Files\Core Temp\Core Temp.exe")
    ));
}

#[test]
fn valid_app_executable_exempts_declared_targets() {
    let targets = vec!["bulk-crap-uninstaller.exe".to_string()];
    let p = |s: &str| std::path::PathBuf::from(s);
    assert!(AppScanner::is_valid_app_executable(
        &p(r"C:\Program Files\BCUninstaller\Bulk-Crap-Uninstaller.exe"),
        &targets
    ));
    for aux in [
        "unins000.exe",
        "Update.exe",
        "crashpad_handler.exe",
        "elevate.exe",
    ] {
        assert!(
            !AppScanner::is_valid_app_executable(&p(r"C:\App").join(aux), &targets),
            "{aux}"
        );
    }
    assert!(!AppScanner::is_valid_app_executable(
        &p(r"C:\Users\x\AppData\Local\Temp\Bulk-Crap-Uninstaller.exe"),
        &targets
    ));
}

#[test]
fn clean_display_icon_handles_quotes_and_index_in_any_order() {
    let expected = Some(std::path::PathBuf::from(r"C:\Program Files\App\app.exe"));
    for raw in [
        r#""C:\Program Files\App\app.exe,0""#,
        r#""C:\Program Files\App\app.exe",0"#,
        r#"C:\Program Files\App\app.exe,-101"#,
        r#"  "C:\Program Files\App\app.exe" , 0 "#,
    ] {
        assert_eq!(AppScanner::clean_display_icon(raw), expected, "{raw}");
    }
    assert_eq!(
        AppScanner::clean_display_icon(r#""C:\Users\Public\Desktop\App.lnk",0"#),
        Some(std::path::PathBuf::from(r"C:\Users\Public\Desktop\App.lnk"))
    );
}

#[test]
fn find_exe_prefers_newest_squirrel_app_dir_over_update_exe() {
    let temp_dir = temp_test_dir(".test_squirrel_");
    let root = temp_dir.path();
    std::fs::write(root.join("Update.exe"), b"dummy").unwrap();
    for ver in ["app-3.5.0", "app-3.6.10", "app-3.6.9"] {
        let d = root.join(ver);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("GitHubDesktop.exe"), b"dummy").unwrap();
    }
    let config = ScanConfig {
        target_executables: vec!["GitHubDesktop.exe".to_string()],
        install_dirs: vec!["GitHubDesktop".to_string()],
        search_subdirs: vec![],
    };
    assert_eq!(
        AppScanner::find_exe_in_directory(root, &config).map(std::path::PathBuf::from),
        Some(root.join("app-3.6.10").join("GitHubDesktop.exe"))
    );
}

#[test]
fn find_exe_does_not_guess_in_multi_binary_directory() {
    let temp_dir = temp_test_dir(".test_multi_exe_");
    let root = temp_dir.path();
    std::fs::write(root.join("foo.exe"), b"dummy").unwrap();
    std::fs::write(root.join("bar.exe"), b"dummy").unwrap();
    let config = ScanConfig {
        target_executables: vec!["demo.exe".to_string()],
        install_dirs: vec!["demo".to_string()],
        search_subdirs: vec![],
    };
    assert!(AppScanner::find_exe_in_directory(root, &config).is_none());
    // 文件名与配置词元一致时多二进制目录也可采纳
    std::fs::write(root.join("Demo.exe"), b"dummy").unwrap();
    let found = AppScanner::find_exe_in_directory(root, &config).unwrap();
    assert!(found.to_lowercase().ends_with("demo.exe"));
}

#[test]
fn bulk_crap_uninstaller_resolves_as_declared_target() {
    let temp_dir = temp_test_dir(".test_bcu_");
    let root = temp_dir.path();
    std::fs::write(root.join("Bulk-Crap-Uninstaller.exe"), b"dummy").unwrap();
    std::fs::write(root.join("unins000.exe"), b"dummy").unwrap();
    let config = ScanConfig {
        target_executables: vec!["Bulk-Crap-Uninstaller.exe".to_string()],
        install_dirs: vec!["BCUninstaller".to_string()],
        search_subdirs: vec![],
    };
    let found = AppScanner::find_exe_in_directory(root, &config).unwrap();
    assert!(found.ends_with("Bulk-Crap-Uninstaller.exe"));
}

#[test]
fn installer_asset_identifiers_are_detected() {
    use super::types::is_installer_asset_identifier as asset;
    for (id, repo, name) in [
        (
            "npp.8.9.8.Installer.arm64.exe",
            "notepad-plus-plus",
            "Notepad++",
        ),
        ("GitHubDesktopSetup-x64.exe", "desktop", "GitHub Desktop"),
        ("rio-portable-aarch64.exe", "rio", "Rio"),
        (
            "SQLiteDatabaseBrowserPortable_3.13.1.paf.exe",
            "sqlitebrowser",
            "DB Browser",
        ),
        ("Wave-win32-x64.exe", "waveterm", "Wave Terminal"),
        (
            "OpenShellSetup_4_4_198.exe",
            "open-shell-menu",
            "Open-Shell",
        ),
    ] {
        assert!(asset(id, repo, name), "{id}");
    }
    for (id, repo, name) in [
        (
            "Bulk-Crap-Uninstaller.exe",
            "bulk-crap-uninstaller",
            "BCUninstaller",
        ),
        ("x64dbg.exe", "x64dbg", "x64dbg"),
        ("obs64.exe", "obs-studio", "OBS Studio"),
        ("mpv.net.exe", "mpv.net", "mpv.net"),
        ("Playnite.DesktopApp.exe", "playnite", "Playnite"),
        ("terminal.exe", "terminal", "Windows Terminal"),
    ] {
        assert!(!asset(id, repo, name), "{id}");
    }
}

#[cfg(target_os = "windows")]
#[test]
fn scan_config_keeps_repo_candidates_alongside_curated_identifiers() {
    let mut cat = create_mock_catalog().remove(0);
    cat.repo = "motrix".to_string();
    cat.name = "Motrix".to_string();
    cat.identifiers.insert(
        "windows".to_string(),
        vec![
            "Motrix-Setup-1.8.19.exe".to_string(),
            "Motrix.exe".to_string(),
        ],
    );
    let config = ScanConfig::from(&cat);
    assert_eq!(config.target_executables[0], "Motrix.exe");
    assert!(!config
        .target_executables
        .iter()
        .any(|t| t.contains("Setup")));
    assert!(config
        .target_executables
        .contains(&"motrix.exe".to_string()));
}

#[test]
fn test_parse_install_date_to_unix() {
    use crate::registry::parse_install_date_to_unix;

    // YYYYMMDD
    let ts = parse_install_date_to_unix("20260915");
    assert!(ts.is_some());
    let ts_val = ts.unwrap();

    // YYYY-MM-DD
    let ts2 = parse_install_date_to_unix("2026-09-15");
    assert_eq!(ts2, Some(ts_val));

    // YYYY/MM/DD
    let ts3 = parse_install_date_to_unix("2026/09/15");
    assert_eq!(ts3, Some(ts_val));

    // YYYY.MM.DD
    let ts4 = parse_install_date_to_unix("2026.09.15");
    assert_eq!(ts4, Some(ts_val));

    // Invalid dates
    assert_eq!(parse_install_date_to_unix(""), None);
    assert_eq!(parse_install_date_to_unix("not-a-date"), None);
    assert_eq!(parse_install_date_to_unix("20261301"), None);
}

#[test]
fn test_detect_path_installed_at() {
    let temp_file = tempfile::NamedTempFile::new().unwrap();
    let ts = AppScanner::detect_path_installed_at(temp_file.path().to_str().unwrap());
    assert!(ts.is_some());
    let now = super::types::now_secs();
    assert!((ts.unwrap() - now).abs() <= 10);

    assert_eq!(
        AppScanner::detect_path_installed_at(r"C:\non_existent_folder_xyz_123\not_real.exe"),
        None
    );
}

#[test]
fn test_find_exe_in_directory_deterministic() {
    let temp_dir = temp_test_dir(".test_find_exe_");
    let root = temp_dir.path();
    let config = ScanConfig {
        target_executables: vec!["demo-app.exe".to_string(), "demo.exe".to_string()],
        install_dirs: vec!["demo-app".to_string()],
        search_subdirs: vec!["bin/x64".to_string()],
    };

    // 1. 空目录返回 None
    assert!(AppScanner::find_exe_in_directory(root, &config).is_none());

    // 2. 存在匹配可执行文件时返回完整路径
    let target = root.join("demo-app.exe");
    std::fs::write(&target, b"dummy").unwrap();
    assert_eq!(
        AppScanner::find_exe_in_directory(root, &config).map(std::path::PathBuf::from),
        Some(target.clone())
    );
    std::fs::remove_file(&target).unwrap();

    // 3. 存在子目录匹配 (search_subdirs)
    let sub = root.join("bin").join("x64");
    std::fs::create_dir_all(&sub).unwrap();
    let sub_target = sub.join("demo.exe");
    std::fs::write(&sub_target, b"dummy").unwrap();
    assert_eq!(
        AppScanner::find_exe_in_directory(root, &config).map(std::path::PathBuf::from),
        Some(sub_target.clone())
    );
    std::fs::remove_file(&sub_target).unwrap();

    // 4. 单 exe 浅遍历推断（排除安装包与卸载程序）
    let single_exe = root.join("any_unique_name.exe");
    std::fs::write(&single_exe, b"dummy").unwrap();
    let uninstaller = root.join("unins000.exe");
    std::fs::write(&uninstaller, b"dummy").unwrap();
    assert_eq!(
        AppScanner::find_exe_in_directory(root, &config).map(std::path::PathBuf::from),
        Some(single_exe)
    );
}

#[test]
fn test_resolve_lnk_target_safety() {
    // 1. 不存在的文件应安全返回 None
    assert!(
        AppScanner::resolve_lnk_target(std::path::Path::new(r"C:\non_existent_file.lnk")).is_none()
    );

    // 2. 小于 76 字节或损坏的数据应安全返回 None 而不 Panic
    let temp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(temp.path(), b"invalid header data").unwrap();
    assert!(AppScanner::resolve_lnk_target(temp.path()).is_none());
}

#[test]
fn test_resolve_lnk_target_fixture() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture_path = std::path::Path::new(manifest_dir)
        .join("tests")
        .join("fixtures")
        .join("sample_cmd.lnk");

    assert!(
        fixture_path.is_file(),
        "missing required scanner fixture: {}",
        fixture_path.display()
    );
    let resolved = AppScanner::resolve_lnk_target(&fixture_path);
    #[cfg(target_os = "windows")]
    {
        assert!(resolved.is_some(), "should resolve sample_cmd.lnk target");
        let target = resolved.unwrap();
        assert!(
            target.to_string_lossy().to_lowercase().ends_with("cmd.exe"),
            "target should end with cmd.exe, got: {:?}",
            target
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        // Windows 快捷方式目标在 Linux 上不可能存在：解析必须优雅返回 None，绝不 panic。
        assert!(resolved.is_none());
    }
}

#[test]
fn test_resolve_installed_app_path_non_existent() {
    // 测试不存在的应用返回 None，绝不产生假路径或 Panic（在任何纯净环境/CI 均稳定）
    let non_existent =
        AppScanner::resolve_installed_app_path("NonExistentApp999", "non-existent-app-999", None);
    assert!(non_existent.is_none());
}

#[test]
fn test_resolve_installed_app_path_deterministic() {
    let test_app_id = "fixture/deterministic-test-app";
    let portable_dir = crate::paths::portable_app_dir(test_app_id, None);
    std::fs::create_dir_all(portable_dir.parent().unwrap()).unwrap();
    std::fs::create_dir(&portable_dir).expect("test directory must be unused");
    let fake_exe = portable_dir.join("deterministic-test-app.exe");
    std::fs::write(&fake_exe, b"MZ fake executable").expect("failed to write fake exe");
    std::fs::write(
        portable_dir.join(yezi_model::path_utils::YEZI_MANIFEST_FILE),
        serde_json::json!({"schema": 1, "app_id": test_app_id, "files": ["deterministic-test-app.exe"]}).to_string(),
    ).unwrap();

    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _guard = Cleanup(portable_dir.clone());

    let resolved =
        AppScanner::resolve_installed_app_path("Deterministic Test App", test_app_id, None);
    assert!(resolved.is_some(), "should resolve deterministic test app");
    assert_eq!(std::path::PathBuf::from(resolved.unwrap()), fake_exe);
}

// 本地开发环境专用测试（依赖本机存量软件与全盘扫描，仅按需执行: cargo test -- --ignored）

#[ignore = "requires Clash Verge shortcut installed at C:\\ProgramData\\..."]
#[test]
fn test_resolve_lnk_target_local() {
    let lnk = std::path::Path::new(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Clash Verge.lnk",
    );
    if lnk.exists() {
        let target = AppScanner::resolve_lnk_target(lnk);
        assert!(target.is_some());
    }
}

#[ignore = "requires real local installed apps (e.g. Clash Verge, WezTerm, qBittorrent, Oh My Posh)"]
#[test]
fn test_resolve_installed_app_path_real() {
    // 测试真实系统环境中存量软件的多源嗅探能力（注册表/多磁盘/快捷方式解构）
    let path1 = AppScanner::resolve_installed_app_path(
        "Clash Verge Rev",
        "clash-verge-rev",
        Some("clash-verge-rev"),
    );
    let path2 = AppScanner::resolve_installed_app_path("WezTerm", "wezterm", Some("wezterm"));

    let path3 =
        AppScanner::resolve_installed_app_path("qBittorrent", "qbittorrent", Some("qBittorrent"));

    let _path4 =
        AppScanner::resolve_installed_app_path("Oh My Posh", "oh-my-posh", Some("oh-my-posh"));

    assert!(path1.is_some() || path2.is_some() || path3.is_some());
}

#[ignore = "benchmark/exploratory scan on local host, runs across all catalog items"]
#[test]
fn test_batch_detect_catalog_apps() {
    let catalog = load_test_catalog();
    let mut detected = Vec::new();
    for cat in &catalog {
        if let Some(path) =
            AppScanner::resolve_installed_app_path(&cat.name, &cat.id, Some(&cat.repo))
        {
            detected.push((cat.id.clone(), cat.name.clone(), path));
        }
    }
    assert!(
        detected.len() <= catalog.len(),
        "detected apps must be a subset of catalog"
    );
}

#[test]
fn test_match_unmanaged_filters_managed_with_canonical_healing_and_no_fabrication() {
    let mut catalog = create_mock_catalog();
    catalog.push(CatalogItem {
        release_repo: None,
        id: "rustdesk/rustdesk".to_string(),
        name: "RustDesk".to_string(),
        owner: "rustdesk".to_string(),
        repo: "rustdesk".to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "system".to_string(),
        category_name: "系统实用".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v1.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "AGPL-3.0".to_string(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: None,
        identifiers: std::collections::HashMap::new(),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec![],
    });
    let scanned = vec![
        ScannedRawApp {
            display_name: "VLC media player".to_string(),
            display_version: String::new(),
            publisher: Some("VideoLAN".to_string()),
            install_location: None,
            display_icon: None,
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "RustDesk".to_string(),
            display_version: String::new(),
            publisher: Some("RustDesk".to_string()),
            install_location: None,
            display_icon: None,
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
        ScannedRawApp {
            display_name: " utterly-unrelated-thing ".to_string(),
            display_version: String::new(),
            publisher: None,
            install_location: None,
            display_icon: None,
            uninstall_string: None,
            installed_at: None,
            ..Default::default()
        },
    ];
    // 大小写漂移行 `RustDesk/RustDesk` 经 canonical 归一识别为已纳管并剔除
    let results =
        AppScanner::match_unmanaged(&scanned, &catalog, ["RustDesk/RustDesk".to_string()]);
    assert_eq!(results.len(), 1, "only unmanaged VLC should remain");
    assert_eq!(results[0].catalog_id, "videolan/vlc");
}

#[test]
fn test_format_fixed_version() {
    use super::version::format_fixed_version;
    assert_eq!(
        format_fixed_version([0, 1, 3853, 0]).as_deref(),
        Some("0.1.3853")
    );
    assert_eq!(
        format_fixed_version([1, 2, 3, 4]).as_deref(),
        Some("1.2.3.4")
    );
    assert_eq!(format_fixed_version([2, 0, 0, 0]).as_deref(), Some("2.0.0"));
    assert_eq!(format_fixed_version([0, 0, 0, 0]), None);
}

fn registry_entry(version: &str, location: Option<&str>, icon: Option<&str>) -> ScannedRawApp {
    ScannedRawApp {
        display_name: "Magpie".to_string(),
        display_version: version.to_string(),
        publisher: None,
        install_location: location.map(str::to_string),
        display_icon: icon.map(str::to_string),
        uninstall_string: None,
        installed_at: None,
        ..Default::default()
    }
}

#[test]
fn test_detect_local_version_prefers_registry_then_executable() {
    let exe = |_: &str| Some("0.1.3853".to_string());
    assert_eq!(
        AppScanner::detect_local_version("v2.0.0", Some("a.exe"), exe).as_deref(),
        Some("v2.0.0")
    );
    assert_eq!(
        AppScanner::detect_local_version("  ", Some("a.exe"), exe).as_deref(),
        Some("0.1.3853")
    );
    // 都没有时版本未知，不回落到收录库版本
    assert_eq!(AppScanner::detect_local_version("", None, exe), None);
    assert_eq!(
        AppScanner::detect_local_version("", Some("a.exe"), |_| None),
        None
    );
}

#[test]
fn test_detect_installed_version_matches_registry_entry_by_path() {
    let entries = vec![
        registry_entry("9.9.9", Some(r"C:\Users\me\AppData\Local\Programs"), None),
        registry_entry(
            "",
            Some(r"C:\Users\me\AppData\Local\Programs\magpie\"),
            None,
        ),
        registry_entry("1.0.0", Some(r"C:\Other"), None),
    ];
    let exe = |p: &str| {
        assert!(p.ends_with("magpie.exe"));
        Some("0.1.3853".to_string())
    };
    // 取安装目录最长的那条（magpie 自身条目，版本为空 → 读主程序）
    assert_eq!(
        AppScanner::detect_installed_version(
            &entries,
            "c:/users/me/appdata/local/programs/magpie/magpie.exe",
            exe
        )
        .as_deref(),
        Some("0.1.3853")
    );

    let by_icon = vec![registry_entry(
        "3.1.0",
        None,
        Some(r#""C:\Tools\foo.exe",0"#),
    )];
    assert_eq!(
        AppScanner::detect_installed_version(&by_icon, r"C:\Tools\foo.exe", |_| None).as_deref(),
        Some("3.1.0")
    );

    // 找到条目但注册表与主程序都没有版本：返回空串（版本未知）
    assert_eq!(
        AppScanner::detect_installed_version(
            &entries,
            r"C:\Users\me\AppData\Local\Programs\magpie",
            |_| panic!("a directory is not an executable")
        )
        .as_deref(),
        Some("")
    );

    // 找不到注册表条目时保持原版本，不读主程序
    assert_eq!(
        AppScanner::detect_installed_version(&entries, r"D:\Portable\magpie.exe", |_| {
            panic!("must not read exe without a registry entry")
        }),
        None
    );
}

#[test]
fn test_same_version_ignores_v_prefix_and_whitespace() {
    use super::version::same_version;
    assert!(same_version("v0.1.4095", "0.1.4095"));
    assert!(same_version(" V1.2.3 ", "v1.2.3"));
    assert!(!same_version("0.1.3853", "v0.1.4095"));
    assert!(!same_version("", "1.0.0"));
}

#[cfg(target_os = "windows")]
#[test]
fn test_read_exe_version_reads_system_executable() {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let notepad = format!(r"{windir}\System32\notepad.exe");
    let version = AppScanner::read_exe_version(&notepad).expect("notepad has a version resource");
    assert!(version.split('.').count() >= 3, "{version}");
    assert_eq!(
        AppScanner::read_exe_version(&format!(r"{windir}\System32")),
        None
    );
    assert_eq!(
        AppScanner::read_exe_version(r"Z:\definitely\missing.exe"),
        None
    );
}

#[test]
fn desktop_entry_ignores_spec_version_and_action_sections() {
    use super::linux::parse_desktop_entry_content;
    let content = "[Desktop Entry]\nVersion=1.0\nType=Application\nName=Motrix\nX-AppImage-Version=2.4.1\nExec=/opt/Motrix/motrix %U\nIcon=motrix\n\n[Desktop Action new-window]\nName=New Window\nExec=/usr/bin/other --new\n";
    let parsed = parse_desktop_entry_content("motrix", content).expect("parsed");
    assert_eq!(parsed.name, "Motrix");
    assert_eq!(parsed.version, "2.4.1");
    assert_eq!(parsed.exec_bin.as_deref(), Some("/opt/Motrix/motrix"));

    let no_appimage = "[Desktop Entry]\nVersion=1.0\nType=Application\nName=VLC\n";
    assert_eq!(
        parse_desktop_entry_content("org.videolan.VLC", no_appimage)
            .unwrap()
            .version,
        ""
    );
    assert!(
        parse_desktop_entry_content("x", "[Desktop Entry]\nName=X\nNoDisplay=true\n").is_none()
    );
    assert!(parse_desktop_entry_content("x", "[Desktop Entry]\nName=X\nType=Link\n").is_none());
}

#[test]
fn distro_package_versions_reduce_to_upstream() {
    use super::linux::{
        clean_distro_package_version as clean, parse_appimage_stem, parse_dpkg_search_output,
        parse_dpkg_versions,
    };
    assert_eq!(clean("1:3.0.21-1build2"), "3.0.21");
    assert_eq!(clean("3.0.21-1ubuntu2"), "3.0.21");
    assert_eq!(clean("2.40.0-1.fc40"), "2.40.0");
    assert_eq!(clean("1.2.3+dfsg-2deb12u1"), "1.2.3");
    assert_eq!(clean("5.4"), "5.4");

    let owners = parse_dpkg_search_output(
        "vlc-bin:amd64: /usr/bin/vlc\ndiversion by x from: /usr/bin/y\ngit: /usr/bin/git\n",
    );
    assert_eq!(
        owners.get("/usr/bin/vlc").map(String::as_str),
        Some("vlc-bin")
    );
    assert_eq!(owners.get("/usr/bin/git").map(String::as_str), Some("git"));
    let versions = parse_dpkg_versions("vlc-bin\t3.0.21-1\ngit\t1:2.43.0-1ubuntu7\n");
    assert_eq!(
        versions.get("git").map(String::as_str),
        Some("1:2.43.0-1ubuntu7")
    );

    assert_eq!(
        parse_appimage_stem("Motrix-1.8.19-x86_64"),
        ("Motrix".to_string(), "1.8.19".to_string())
    );
    assert_eq!(
        parse_appimage_stem("Obsidian_v1.6.7_arm64"),
        ("Obsidian".to_string(), "1.6.7".to_string())
    );
    assert_eq!(
        parse_appimage_stem("tool"),
        ("tool".to_string(), String::new())
    );
}

#[test]
fn scoop_layout_produces_scoop_entries() {
    use super::registry::scan_scoop_apps_in_dir;
    let temp_dir = temp_test_dir(".test_scoop_");
    let apps = temp_dir.path().join("apps");
    let current = apps.join("ripgrep").join("current");
    std::fs::create_dir_all(&current).unwrap();
    std::fs::write(current.join("rg.exe"), b"dummy").unwrap();
    std::fs::write(
        current.join("manifest.json"),
        r#"{"version":"14.1.0","homepage":"https://github.com/BurntSushi/ripgrep","bin":"rg.exe"}"#,
    )
    .unwrap();
    let gui = apps.join("notepadplusplus").join("current");
    std::fs::create_dir_all(&gui).unwrap();
    std::fs::write(gui.join("notepad++.exe"), b"dummy").unwrap();
    std::fs::write(
        gui.join("manifest.json"),
        r#"{"version":"8.6.9","bin":[["notepad++.exe","npp"]],"shortcuts":[["notepad++.exe","Notepad++"]]}"#,
    )
    .unwrap();
    std::fs::create_dir_all(apps.join("scoop").join("current")).unwrap();

    let found = scan_scoop_apps_in_dir(&apps);
    assert_eq!(found.len(), 2);
    let npp = &found[0];
    assert_eq!(npp.display_name, "Notepad++");
    assert_eq!(npp.registry_key.as_deref(), Some("notepadplusplus"));
    let rg = &found[1];
    assert_eq!(rg.display_name, "ripgrep");
    assert_eq!(rg.display_version, "14.1.0");
    assert_eq!(rg.source_kind, Some(SourceKind::Scoop));
    assert!(rg.display_icon.as_deref().unwrap().ends_with("rg.exe"));
    assert!(rg.install_location.as_deref().unwrap().ends_with("current"));
}

#[test]
fn wix_components_and_uninstall_strings_stay_on_their_own_app() {
    use super::registry::{match_wix_component_location, uninstall_string_parent_dir};
    let mut comps = std::collections::BTreeMap::new();
    comps.insert("core".to_string(), r"C:\Core".to_string());
    comps.insert("sdk".to_string(), r"C:\SDK".to_string());
    comps.insert(
        "wireshark core".to_string(),
        r"C:\Program Files\Wireshark".to_string(),
    );
    assert_eq!(match_wix_component_location("Core Temp", &comps), None);
    assert_eq!(match_wix_component_location("SDK Tools", &comps), None);
    assert_eq!(match_wix_component_location("PicGo", &comps), None);
    assert_eq!(
        match_wix_component_location("Wireshark", &comps).as_deref(),
        Some(r"C:\Program Files\Wireshark")
    );
    assert_eq!(
        match_wix_component_location("core", &comps).as_deref(),
        Some(r"C:\Core")
    );

    assert_eq!(
        uninstall_string_parent_dir(r#""D:\Apps\PicGo\Uninstall PicGo.exe" /allusers"#).as_deref(),
        Some(r"D:\Apps\PicGo")
    );
    assert_eq!(
        uninstall_string_parent_dir(r"C:\Program Files\Foo Bar\uninst.exe /S").as_deref(),
        Some(r"C:\Program Files\Foo Bar")
    );
    assert_eq!(
        uninstall_string_parent_dir("MsiExec.exe /X{12345678-1234-1234-1234-123456789012}"),
        None
    );
    assert_eq!(
        uninstall_string_parent_dir(r"C:\Windows\System32\rundll32.exe foo.dll,Uninstall"),
        None
    );
    assert_eq!(
        uninstall_string_parent_dir(r"C:\Program Files\uninst.exe"),
        None
    );
    assert_eq!(uninstall_string_parent_dir(r"C:\uninst.exe"), None);
}

#[test]
fn registry_key_labels_skip_guids_and_inno_suffix() {
    use super::registry::registry_key_label as label;
    assert_eq!(label("VSCode_is1").as_deref(), Some("VSCode"));
    assert_eq!(label("VideoLAN.VLC").as_deref(), Some("VideoLAN.VLC"));
    assert_eq!(label("{6F320B93-EE3C-4826-85E0-ADF79F8D4C61}"), None);
    assert_eq!(label("{6F320B93-EE3C-4826-85E0-ADF79F8D4C61}_is1"), None);
    assert_eq!(label("  "), None);
}

#[test]
fn registry_merge_fills_missing_fields_only() {
    use super::registry::merge_missing_fields;
    let mut a = ScannedRawApp {
        display_name: "App".into(),
        display_version: "1.2".into(),
        publisher: Some("Org".into()),
        ..Default::default()
    };
    merge_missing_fields(
        &mut a,
        ScannedRawApp {
            display_name: "App".into(),
            display_version: "1.2".into(),
            publisher: Some("Other".into()),
            install_location: Some(r"C:\App".into()),
            registry_key: Some("App".into()),
            ..Default::default()
        },
    );
    assert_eq!(a.publisher.as_deref(), Some("Org"));
    assert_eq!(a.install_location.as_deref(), Some(r"C:\App"));
    assert_eq!(a.registry_key.as_deref(), Some("App"));
}

#[test]
fn installed_at_is_read_from_cached_entries() {
    let entries = vec![ScannedRawApp {
        display_name: "Motrix".into(),
        install_location: Some(r"Z:\definitely\missing\Motrix".into()),
        installed_at: Some(1_700_000_000),
        ..Default::default()
    }];
    assert_eq!(
        AppScanner::detect_installed_at_from_entries(
            &entries,
            r"Z:\definitely\missing\Motrix\Motrix.exe"
        ),
        Some(1_700_000_000)
    );
    assert_eq!(
        AppScanner::detect_installed_at_from_entries(&entries, r"Z:\elsewhere\x.exe"),
        None
    );
}

#[test]
fn normalize_app_title_strips_version_arch_and_scope_noise() {
    use super::matcher::normalize_app_title as n;
    assert_eq!(n("Motrix 1.8.19"), "motrix");
    assert_eq!(n("7-Zip 24.08 (x64)"), "7-zip");
    assert_eq!(n("Mozilla Firefox (x64 zh-CN)"), "mozilla firefox");
    assert_eq!(
        n("Microsoft Visual Studio Code (User)"),
        "microsoft visual studio code"
    );
    assert_eq!(n("Notepad++ (64-bit x64)"), "notepad++");
    assert_eq!(n("VLC media player 3.0.21"), "vlc media player");
    assert_eq!(n("WinRAR 7.01 (64-bit)"), "winrar");
    assert_eq!(n("  Some   App  v2.0.1-beta x64 "), "some app");
    // 名称本身的数字与非标注括号保留
    assert_eq!(n("Warzone 2100"), "warzone 2100");
    assert_eq!(n("Tool (Portable Edition)"), "tool (portable edition)");
}

fn catalog_item(id: &str, name: &str, platforms: &[&str]) -> CatalogItem {
    let (owner, repo) = id.split_once('/').unwrap();
    let mut item = create_mock_catalog().remove(0);
    item.id = id.to_string();
    item.name = name.to_string();
    item.owner = owner.to_string();
    item.repo = repo.to_string();
    item.aliases = vec![];
    item.publishers = vec![];
    item.install_dirs = vec![];
    item.identifiers = std::collections::HashMap::new();
    item.description_en = None;
    item.platforms = platforms.iter().map(|p| p.to_string()).collect();
    item
}

#[test]
fn inverted_index_retrieves_only_related_candidates() {
    use super::matcher::CatalogMatchIndex;
    let mut catalog = create_mock_catalog();
    catalog.push(catalog_item("minbrowser/min", "Min", &[]));
    catalog.push(catalog_item("jordanbaird/ice", "Ice", &[]));
    let index = CatalogMatchIndex::build(&catalog);

    let vlc = ScannedRawApp {
        display_name: "VLC media player 3.0.21".into(),
        publisher: Some("VideoLAN".into()),
        ..Default::default()
    };
    assert_eq!(index.candidate_ids(&vlc), vec!["videolan/vlc"]);

    let miniconda = ScannedRawApp {
        display_name: "Miniconda3".into(),
        install_location: Some(r"C:\Users\admin\miniconda3".into()),
        ..Default::default()
    };
    assert!(index.candidate_ids(&miniconda).is_empty());
    let wps = ScannedRawApp {
        display_name: "WPS Office".into(),
        install_location: Some(r"C:\Program Files\WPS Office".into()),
        ..Default::default()
    };
    assert!(index.candidate_ids(&wps).is_empty());
    assert!(AppScanner::match_apps(&[miniconda, wps], &catalog).is_empty());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn short_names_need_corroboration_and_reasons_are_reported() {
    let mut rio = catalog_item("raphamorim/rio", "Rio", &[]);
    rio.identifiers
        .insert("windows".into(), vec!["rio.exe".into()]);
    rio.identifiers.insert("linux".into(), vec!["rio".into()]);
    let catalog = vec![rio];

    let name_only = ScannedRawApp {
        display_name: "Rio".into(),
        ..Default::default()
    };
    assert!(AppScanner::match_apps(&[name_only], &catalog).is_empty());

    let with_exe = ScannedRawApp {
        display_name: "Rio".into(),
        display_icon: Some(if cfg!(target_os = "linux") {
            "/usr/bin/rio".into()
        } else {
            r"C:\Program Files\Rio\rio.exe".into()
        }),
        ..Default::default()
    };
    let results = AppScanner::match_apps(&[with_exe], &catalog);
    assert_eq!(results.len(), 1);
    assert!(results[0].match_reasons.contains(&MatchReason::ExactName));
    assert!(results[0].match_reasons.contains(&MatchReason::Executable));
}

#[test]
fn match_unmanaged_prefilters_platform_and_managed_entries() {
    let other = if cfg!(target_os = "macos") {
        "linux"
    } else {
        "macos"
    };
    let mut mac_only = catalog_item("someone/maconly", "MacOnlyTool", &[other]);
    mac_only.publishers = vec!["Someone".into()];
    let catalog = vec![
        mac_only,
        catalog_item("acme/widgetry", "Widgetry", &[]),
        catalog_item(
            "acme/gizmotron",
            "Gizmotron",
            &[CatalogItem::current_platform_key()],
        ),
    ];
    let scanned = vec![
        ScannedRawApp {
            display_name: "MacOnlyTool".into(),
            publisher: Some("Someone".into()),
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "Widgetry".into(),
            ..Default::default()
        },
        ScannedRawApp {
            display_name: "Gizmotron".into(),
            ..Default::default()
        },
    ];
    assert_eq!(AppScanner::match_apps(&scanned, &catalog).len(), 3);
    let results = AppScanner::match_unmanaged(&scanned, &catalog, ["ACME/Widgetry".to_string()]);
    let ids: Vec<&str> = results.iter().map(|r| r.catalog_id.as_str()).collect();
    assert_eq!(ids, vec!["acme/gizmotron"]);
}

#[test]
fn macos_bundle_display_icon_and_contents_macos_resolution() {
    let mac_exe = "/Applications/Obsidian.app/Contents/MacOS/Obsidian";
    assert_eq!(
        AppScanner::clean_display_icon(mac_exe),
        Some(std::path::PathBuf::from(mac_exe))
    );
    assert_eq!(
        AppScanner::clean_display_icon("/Applications/Obsidian.app"),
        Some(std::path::PathBuf::from("/Applications/Obsidian.app"))
    );

    let temp_dir = temp_test_dir(".test_mac_app_");
    let bundle = temp_dir.path().join("Obsidian.app");
    let macos_dir = bundle.join("Contents").join("MacOS");
    std::fs::create_dir_all(&macos_dir).unwrap();
    let bin = macos_dir.join("Obsidian");
    std::fs::write(&bin, b"dummy").unwrap();
    let config = ScanConfig {
        target_executables: vec!["Obsidian".to_string()],
        install_dirs: vec!["Obsidian.app".to_string()],
        search_subdirs: vec![],
    };
    assert_eq!(
        AppScanner::find_exe_in_directory(&bundle, &config).as_deref(),
        Some(bin.to_string_lossy().as_ref())
    );

    let mut cat = catalog_item("obsidianmd/obsidian", "Obsidian", &[]);
    cat.identifiers.insert(
        CatalogItem::current_platform_key().to_string(),
        vec!["Obsidian".into()],
    );
    let scanned = ScannedRawApp {
        display_name: "笔记工具".into(),
        display_icon: Some(mac_exe.into()),
        install_location: Some("/Applications/Obsidian.app".into()),
        source_kind: Some(SourceKind::MacosApp),
        ..Default::default()
    };
    let results = AppScanner::match_apps(&[scanned], &[cat]);
    assert_eq!(results.len(), 1);
    assert!(results[0].match_reasons.contains(&MatchReason::Executable));
    assert!(results[0].confidence >= 0.48);
}

#[test]
fn mid_string_name_match_requires_multi_token_sequence() {
    let mut single = catalog_item("acme/obsidian", "Obsidian", &[]);
    single.publishers = vec!["Acme".into()];
    let mut multi = catalog_item("obsproject/obs-studio", "OBS Studio", &[]);
    multi.publishers = vec!["OBS Project".into()];
    let catalog = vec![single, multi];

    // 单词（即使 >= 5 字符）出现在名称中段不触发词序列包含（+0.32），仅靠发布者 0.22 不足以过线
    let single_mid = ScannedRawApp {
        display_name: "My Obsidian Helper".into(),
        publisher: Some("Acme".into()),
        ..Default::default()
    };
    assert!(AppScanner::match_apps(&[single_mid], &catalog).is_empty());

    // 完整多词元序列（>= 2 个词，长度 >= 5）出现在中段可触发 +0.32，叠加发布者 +0.22 达 0.54
    let multi_mid = ScannedRawApp {
        display_name: "Portable OBS Studio Edition".into(),
        publisher: Some("OBS Project".into()),
        ..Default::default()
    };
    let results = AppScanner::match_apps(&[multi_mid], &catalog);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].catalog_id, "obsproject/obs-studio");
    assert!(results[0].match_reasons.contains(&MatchReason::PrefixName));
}

#[test]
fn a_portable_manifest_prevents_discovery_under_a_colliding_repository() {
    let root = temp_test_dir(".test_owner_");
    let dir = root.path().join("acme-cli-motrix");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("motrix.exe"), b"fake-exe").unwrap();
    std::fs::write(
        dir.join(yezi_model::path_utils::YEZI_MANIFEST_FILE),
        r#"{"schema":1,"app_id":"acme/cli-motrix","files":["motrix.exe"]}"#,
    )
    .unwrap();
    let scanned = super::custom_paths::scan_portable_dir(root.path());
    assert_eq!(scanned.len(), 1);
    let incorrect = catalog_item("acme-cli/motrix", "Motrix", &[]);
    assert!(AppScanner::match_apps(&scanned, &[incorrect]).is_empty());
    let owner = catalog_item("acme/cli-motrix", "Motrix", &[]);
    let matched = AppScanner::match_apps(&scanned, &[owner]);
    assert_eq!(matched[0].catalog_id, "acme/cli-motrix");
    assert!(matched[0]
        .match_reasons
        .contains(&MatchReason::PortableDirId));
}

#[test]
fn scan_portable_dir_detects_owner_repo_subdirs_as_independent_source() {
    // portable_dir 是独立扫描源：自定义扫描路径为空时也会被扫描
    let temp = temp_test_dir(".test_portable_scan_");
    let app_dir = temp.path().join("anomalyco-opencode");
    let hidden_dir = temp.path().join(".cache");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::create_dir_all(&hidden_dir).unwrap();
    let exe = app_dir.join("OpenCode.exe");
    std::fs::write(&exe, b"fake-exe").unwrap();
    std::fs::write(hidden_dir.join("ignored.exe"), b"fake").unwrap();

    let found = super::custom_paths::scan_portable_dir(temp.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].source_kind, Some(SourceKind::PortableDir));
    assert_eq!(found[0].registry_key.as_deref(), Some("anomalyco-opencode"));
    assert_eq!(
        found[0].install_location.as_deref(),
        Some(app_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        found[0].display_icon.as_deref(),
        Some(exe.to_string_lossy().as_ref())
    );
    assert!(super::custom_paths::scan_portable_dir(&temp.path().join("missing")).is_empty());

    let custom_dirs: Vec<std::path::PathBuf> = Vec::new();
    let all = AppScanner::scan_all_sources(Some(temp.path()), None, &custom_dirs);
    assert!(all
        .iter()
        .any(|a| a.source_kind == Some(SourceKind::PortableDir)
            && a.registry_key.as_deref() == Some("anomalyco-opencode")));
}

#[test]
fn a_shared_root_must_not_strip_the_portable_manifest_owner() {
    let temp = temp_test_dir(".test_overlap_managed_");
    let dir = temp.path().join("acme-tool");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("acme-tool.exe"), b"tool").unwrap();
    std::fs::write(dir.join("other.exe"), b"related").unwrap();
    std::fs::write(
        dir.join(".yezi-manifest.json"),
        r#"{"schema":1,"app_id":"acme/tool","files":["acme-tool.exe","other.exe"]}"#,
    )
    .unwrap();
    let mut sources = super::SourceAccumulator::new(vec![]);
    sources.extend_placements(Some(temp.path()), Some(&dir));
    assert_eq!(sources.out.len(), 1);
    assert_eq!(sources.out[0].portable_owner.as_deref(), Some("acme/tool"));
}

#[test]
fn distinct_posix_directories_do_not_hide_shared_sources() {
    let mut covered = super::registry::CoveredPaths::default();
    covered.insert(&ScannedRawApp {
        install_location: Some("/home/u/mine/tool".into()),
        ..Default::default()
    });
    assert!(!covered.covers("/home/u/Mine/tool"));
    assert!(covered.covers("/home/u/mine/tool"));
}

#[test]
fn nested_shared_commands_are_not_merged_into_one_portable_application() {
    let temp = temp_test_dir(".test_nested_shared_");
    let shared = temp.path().join("commands");
    std::fs::create_dir(&shared).unwrap();
    for name in ["commands.exe", "second.exe"] {
        std::fs::write(shared.join(name), b"fixture").unwrap();
    }
    let mut sources = super::SourceAccumulator::new(vec![]);
    sources.extend_placements(Some(temp.path()), Some(&shared));
    assert_eq!(sources.out.len(), 2, "{:?}", sources.out);
    assert!(sources
        .out
        .iter()
        .all(|app| app.source_kind == Some(SourceKind::SharedDir)));

    let parent = temp.path().join("collection");
    std::fs::create_dir(&parent).unwrap();
    std::fs::write(parent.join("collection.exe"), b"other").unwrap();
    let nested = parent.join("bin");
    std::fs::rename(&shared, &nested).unwrap();
    let mut sources = super::SourceAccumulator::new(vec![]);
    sources.extend_placements(Some(temp.path()), Some(&nested));
    assert_eq!(
        sources
            .out
            .iter()
            .filter(|app| app.source_kind == Some(SourceKind::SharedDir))
            .count(),
        2
    );
    assert!(sources
        .out
        .iter()
        .any(|app| app.source_kind == Some(SourceKind::PortableDir)));
}

#[test]
fn each_program_in_the_shared_directory_is_its_own_app() {
    let temp = temp_test_dir(".test_shared_scan_");
    let dir = temp.path().join("bin");
    std::fs::create_dir_all(dir.join("yezi-apps").join("owner-tool")).unwrap();
    std::fs::write(
        dir.join("yezi-apps").join("owner-tool").join("tool.exe"),
        b"fake",
    )
    .unwrap();
    let scan = || {
        super::custom_paths::scan_shared_dir(&dir)
            .into_iter()
            .map(|app| {
                assert_eq!(app.source_kind, Some(SourceKind::SharedDir));
                assert_eq!(app.install_location, app.display_icon);
                (app.display_name, app.display_icon.unwrap())
            })
            .collect::<Vec<_>>()
    };
    assert!(scan().is_empty(), "subdirectories belong to other apps");

    // The only program is still named after itself, not after the directory.
    let lazygit = dir.join("lazygit.exe");
    std::fs::write(&lazygit, b"fake").unwrap();
    let only = [(
        "lazygit".to_string(),
        lazygit.to_string_lossy().into_owned(),
    )];
    assert_eq!(scan(), only);

    let launcher = dir.join("yzprobe.exe");
    std::fs::write(
        &launcher,
        br#"MZ...<assemblyIdentity name="uv.Trampoline" type="win32"/>"#,
    )
    .unwrap();
    assert!(!super::custom_paths::is_shared_program(&dir, &launcher));
    assert_eq!(scan(), only);
    std::fs::remove_file(launcher).unwrap();

    // Launchers point at programs that live elsewhere.
    for other in ["scrcpy.cmd", "scrcpy.ps1", "notes.txt", "helper.dll"] {
        std::fs::write(dir.join(other), b"fake").unwrap();
    }
    assert_eq!(scan(), only);

    std::fs::write(dir.join("pixi.exe"), b"fake").unwrap();
    std::fs::write(dir.join("Viewer-1.2.3-x86_64.AppImage"), b"fake").unwrap();
    let names: Vec<_> = scan().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["lazygit", "pixi", "Viewer"]);

    // Listing the same directory by hand does not repeat its programs.
    let all = AppScanner::scan_all_sources(None, Some(&dir), std::slice::from_ref(&dir));
    for name in ["lazygit", "pixi"] {
        let found: Vec<_> = all.iter().filter(|a| a.display_name == name).collect();
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(found[0].source_kind, Some(SourceKind::SharedDir));
    }
}

#[test]
fn cli_names_strip_only_windows_command_suffixes() {
    for (file, command) in [
        ("python3.11", "python3.11"),
        ("python3.12", "python3.12"),
        ("demo.alpha.EXE", "demo.alpha"),
        ("demo.beta.cmd", "demo.beta"),
        ("demo.beta.ps1", "demo.beta"),
    ] {
        assert_eq!(super::custom_paths::cli_name(file.as_ref()), command);
    }
}

#[cfg(unix)]
#[test]
fn shared_commands_keep_dotted_names_for_files_and_links() {
    use std::os::unix::fs::PermissionsExt;
    let temp = temp_test_dir(".test_dotted_commands_");
    let bin = temp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let executable = |path: &std::path::Path| {
        std::fs::write(path, b"fixture").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    for name in ["python3.11", "python3.12"] {
        executable(&bin.join(name));
    }
    let programs = super::custom_paths::scan_shared_dir(&bin);
    let names: Vec<_> = programs
        .iter()
        .map(|app| app.display_name.as_str())
        .collect();
    assert_eq!(names, ["python3.11", "python3.12"]);
    for app in programs {
        assert_eq!(app.cli_command.as_ref(), Some(&app.display_name));
        assert_eq!(
            app.install_location.as_deref(),
            bin.join(&app.display_name).to_str()
        );
    }
    let target = temp.path().join("foo.alpha-v1.2.3");
    executable(&target);
    assert!(link_file(&target, &bin.join("foo.alpha")));
    let linked = super::custom_paths::scan_shared_links(&bin);
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].display_name, "foo.alpha");
    assert_eq!(linked[0].cli_command.as_deref(), Some("foo.alpha"));
    assert_eq!(linked[0].display_version, "1.2.3");
}

#[test]
fn unusable_shared_directories_are_not_scanned() {
    let temp = temp_test_dir(".test_shared_refused_");
    let missing = temp.path().join("missing");
    let root = temp.path().ancestors().last().unwrap();
    let system = if cfg!(windows) {
        std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("System32")
    } else {
        "/bin".into()
    };
    for dir in [
        missing.as_path(),
        root,
        &system,
        "src".as_ref(),
        r"\\nas\tools".as_ref(),
    ] {
        assert!(
            super::custom_paths::scan_shared_dir(dir).is_empty(),
            "{}",
            dir.display()
        );
    }
}

#[test]
fn scan_custom_dir_handles_layouts_and_depth_limit() {
    let temp = temp_test_dir(".test_custom_layouts_");

    // 1. 不存在路径静默返回空
    assert!(super::custom_paths::scan_custom_dir(&temp.path().join("does-not-exist")).is_empty());

    // 2. 形态 1：多应用父目录（且不跨入第 3 层深嵌套子目录）
    let parent = temp.path().join("PortableApps");
    let motrix = parent.join("Motrix");
    let obsidian = parent.join("Obsidian");
    let deep_nested = parent
        .join("Container")
        .join("NestedLevel2")
        .join("DeepApp");
    std::fs::create_dir_all(&motrix).unwrap();
    std::fs::create_dir_all(&obsidian).unwrap();
    std::fs::create_dir_all(&deep_nested).unwrap();
    std::fs::write(motrix.join("Motrix.exe"), b"fake").unwrap();
    std::fs::write(obsidian.join("Obsidian.exe"), b"fake").unwrap();
    std::fs::write(deep_nested.join("DeepApp.exe"), b"fake").unwrap();

    let layout1 = super::custom_paths::scan_custom_dir(&parent);
    let names1: Vec<&str> = layout1.iter().map(|a| a.display_name.as_str()).collect();
    assert_eq!(names1, vec!["Motrix", "Obsidian"]);
    assert!(layout1
        .iter()
        .all(|a| a.source_kind == Some(SourceKind::CustomDir)));

    // 3. 形态 2：单个应用目录（含主程序或 bin/ 子目录）
    let single = temp.path().join("MyApp");
    std::fs::create_dir_all(single.join("bin")).unwrap();
    std::fs::write(single.join("bin").join("MyApp.exe"), b"fake").unwrap();
    let layout2 = super::custom_paths::scan_custom_dir(&single);
    assert_eq!(layout2.len(), 1);
    assert_eq!(layout2[0].display_name, "MyApp");
    assert_eq!(layout2[0].source_kind, Some(SourceKind::CustomDir));

    // 4. 形态 3：裸 CLI 可执行目录（.exe 与 .cmd/.ps1 shim，跳过辅助二进制）
    let cli_dir = temp.path().join("bin");
    std::fs::create_dir_all(&cli_dir).unwrap();
    std::fs::write(cli_dir.join("ripgrep.exe"), b"fake").unwrap();
    std::fs::write(cli_dir.join("codex.cmd"), b"@echo off").unwrap();
    std::fs::write(cli_dir.join("codex.ps1"), b"echo ok").unwrap();
    std::fs::write(cli_dir.join("uninstall.exe"), b"aux").unwrap();
    let layout3 = super::custom_paths::scan_custom_dir(&cli_dir);
    let cmds: Vec<Option<&str>> = layout3.iter().map(|a| a.cli_command.as_deref()).collect();
    assert!(cmds.contains(&Some("ripgrep")));
    assert!(cmds.contains(&Some("codex")));
    assert!(!cmds.contains(&Some("uninstall")));
    assert_eq!(
        layout3.len(),
        2,
        "codex.cmd and codex.ps1 deduplicated by stem"
    );
}

#[test]
fn repository_coord_portable_dir_and_multi_source_grouping() {
    let mut opencode = catalog_item("anomalyco/opencode", "OpenCode", &[]);
    opencode.identifiers.insert(
        CatalogItem::current_platform_key().to_string(),
        vec!["OpenCode.exe".into()],
    );
    let mut codex = catalog_item("openai/codex", "Codex", &[]);
    codex.identifiers.insert(
        CatalogItem::current_platform_key().to_string(),
        vec!["codex".into()],
    );
    let catalog = vec![opencode, codex];

    // 1. opencode-ai via npm matches anomalyco/opencode with RepositoryCoord + High
    let npm_opencode = ScannedRawApp {
        display_name: "opencode-ai".into(),
        display_version: "1.2.3".into(),
        install_location: Some(r"C:\npm\node_modules\opencode-ai".into()),
        registry_key: Some("opencode-ai".into()),
        source_kind: Some(SourceKind::Npm),
        repository_url: Some("https://github.com/anomalyco/opencode".into()),
        package_name: Some("opencode-ai".into()),
        cli_command: Some("opencode".into()),
        ..Default::default()
    };
    let npm_matches = AppScanner::match_apps(std::slice::from_ref(&npm_opencode), &catalog);
    assert_eq!(npm_matches.len(), 1);
    assert_eq!(npm_matches[0].catalog_id, "anomalyco/opencode");
    assert_eq!(npm_matches[0].confidence_tier, ConfidenceTier::High);
    assert!(npm_matches[0]
        .match_reasons
        .contains(&MatchReason::RepositoryCoord));

    // 2. @openai/codex via pnpm matches openai/codex with High
    let pnpm_codex = ScannedRawApp {
        display_name: "codex".into(),
        display_version: "0.9.0".into(),
        install_location: Some(r"C:\pnpm\global\5\node_modules\@openai\codex".into()),
        registry_key: Some("@openai/codex".into()),
        source_kind: Some(SourceKind::Pnpm),
        repository_url: Some("git+https://github.com/openai/codex.git".into()),
        package_name: Some("@openai/codex".into()),
        cli_command: Some("codex".into()),
        ..Default::default()
    };
    let codex_matches = AppScanner::match_apps(&[pnpm_codex], &catalog);
    assert_eq!(codex_matches.len(), 1);
    assert_eq!(codex_matches[0].catalog_id, "openai/codex");
    assert_eq!(codex_matches[0].confidence_tier, ConfidenceTier::High);

    // 3. The manifest binds this directory to anomalyco/opencode.
    let portable_opencode = ScannedRawApp {
        display_name: "anomalyco-opencode".into(),
        display_version: "1.0.0".into(),
        install_location: Some(r"C:\Apps\anomalyco-opencode".into()),
        display_icon: Some(r"C:\Apps\anomalyco-opencode\OpenCode.exe".into()),
        registry_key: Some("anomalyco-opencode".into()),
        portable_owner: Some("anomalyco/opencode".into()),
        source_kind: Some(SourceKind::PortableDir),
        ..Default::default()
    };
    let portable_matches = AppScanner::match_apps(&[portable_opencode], &catalog);
    assert_eq!(portable_matches.len(), 1);
    assert_eq!(portable_matches[0].catalog_id, "anomalyco/opencode");
    assert_eq!(portable_matches[0].confidence_tier, ConfidenceTier::High);
    assert!(portable_matches[0]
        .match_reasons
        .contains(&MatchReason::PortableDirId));

    let mut unknown = portable_matches[0].scanned.clone();
    unknown.portable_owner = None;
    assert!(AppScanner::match_apps(&[unknown], &catalog)
        .iter()
        .all(|m| !m.match_reasons.contains(&MatchReason::PortableDirId)));

    // 4. Dual-installed Registry + Npm collapses into 1 AppMatchResult (Registry primary, Npm in alternative_sources)
    let reg_opencode = ScannedRawApp {
        display_name: "OpenCode".into(),
        display_version: "1.2.4".into(),
        install_location: Some(r"C:\Program Files\OpenCode".into()),
        display_icon: Some(r"C:\Program Files\OpenCode\OpenCode.exe".into()),
        source_kind: Some(SourceKind::Registry),
        ..Default::default()
    };
    let dual = AppScanner::match_apps(&[npm_opencode, reg_opencode], &catalog);
    assert_eq!(dual.len(), 1);
    assert_eq!(dual[0].scanned.source_kind, Some(SourceKind::Registry));
    assert_eq!(dual[0].alternative_sources.len(), 1);
    assert_eq!(
        dual[0].alternative_sources[0].scanned.source_kind,
        Some(SourceKind::Npm)
    );
}

#[test]
fn npm_and_pnpm_copies_of_one_package_group_with_npm_primary() {
    let catalog = vec![catalog_item("openai/codex", "Codex", &[])];
    let codex = |kind: SourceKind, loc: &str| ScannedRawApp {
        display_name: "codex".into(),
        display_version: "0.9.0".into(),
        install_location: Some(loc.into()),
        registry_key: Some("@openai/codex".into()),
        source_kind: Some(kind),
        repository_url: Some("openai/codex".into()),
        package_name: Some("@openai/codex".into()),
        cli_command: Some("codex".into()),
        ..Default::default()
    };
    // pnpm 在前输入，主来源仍按固定优先级（同级取更高置信度，再按输入顺序）选出
    let pnpm = codex(
        SourceKind::Pnpm,
        r"C:\pnpm\global\5\node_modules\@openai\codex",
    );
    let npm = codex(SourceKind::Npm, r"C:\npm\node_modules\@openai\codex");
    let grouped = AppScanner::match_apps(&[pnpm, npm], &catalog);
    assert_eq!(grouped.len(), 1);
    let kinds: Vec<Option<SourceKind>> = std::iter::once(grouped[0].scanned.source_kind)
        .chain(
            grouped[0]
                .alternative_sources
                .iter()
                .map(|c| c.scanned.source_kind),
        )
        .collect();
    assert_eq!(kinds.len(), 2);
    assert!(kinds.contains(&Some(SourceKind::Npm)));
    assert!(kinds.contains(&Some(SourceKind::Pnpm)));
    assert!(grouped[0]
        .alternative_sources
        .iter()
        .all(|c| c.confidence_tier == ConfidenceTier::High));
}

#[test]
fn invalid_primary_source_is_replaced_by_valid_alternative() {
    let temp = temp_test_dir(".test_promote_alt_");
    let pkg_dir = temp.path().join("node_modules").join("opencode-ai");
    std::fs::create_dir_all(&pkg_dir).unwrap();

    let mut catalog = catalog_item("anomalyco/opencode", "OpenCode", &[]);
    catalog.identifiers.insert(
        CatalogItem::current_platform_key().to_string(),
        vec!["OpenCode.exe".into()],
    );
    let registry_gone = ScannedRawApp {
        display_name: "OpenCode".into(),
        display_version: "1.2.4".into(),
        install_location: Some(temp.path().join("gone").to_string_lossy().to_string()),
        display_icon: Some(
            temp.path()
                .join("gone")
                .join("OpenCode.exe")
                .to_string_lossy()
                .to_string(),
        ),
        source_kind: Some(SourceKind::Registry),
        ..Default::default()
    };
    let npm = ScannedRawApp {
        display_name: "opencode-ai".into(),
        display_version: "1.2.3".into(),
        install_location: Some(pkg_dir.to_string_lossy().to_string()),
        registry_key: Some("opencode-ai".into()),
        source_kind: Some(SourceKind::Npm),
        repository_url: Some("anomalyco/opencode".into()),
        package_name: Some("opencode-ai".into()),
        cli_command: Some("opencode".into()),
        ..Default::default()
    };
    let grouped = AppScanner::match_apps(&[registry_gone, npm], &[catalog]);
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].scanned.source_kind, Some(SourceKind::Registry));

    let kept = AppScanner::ensure_import_path(
        grouped.into_iter().next().unwrap(),
        &crate::executable::ScanContext::default(),
    )
    .expect("valid npm alternative must survive an invalid primary");
    assert_eq!(kept.scanned.source_kind, Some(SourceKind::Npm));
    assert_eq!(kept.local_version, "1.2.3");
    assert!(kept.alternative_sources.is_empty());
}

#[test]
fn scan_custom_dir_keeps_app_subdirs_and_bare_clis_in_one_parent() {
    let temp = temp_test_dir(".test_mixed_layout_");
    let tools = temp.path().join("Tools");
    let motrix = tools.join("Motrix");
    std::fs::create_dir_all(&motrix).unwrap();
    std::fs::write(motrix.join("Motrix.exe"), b"fake").unwrap();
    std::fs::write(tools.join("rg.exe"), b"fake").unwrap();
    std::fs::write(tools.join("fd.exe"), b"fake").unwrap();

    let found = super::custom_paths::scan_custom_dir(&tools);
    let names: Vec<&str> = found.iter().map(|a| a.display_name.as_str()).collect();
    assert!(names.contains(&"Motrix"), "{names:?}");
    assert!(names.contains(&"rg"), "{names:?}");
    assert!(names.contains(&"fd"), "{names:?}");
    assert_eq!(found.len(), 3);
}

#[test]
fn single_package_json_dir_ignores_site_homepage_and_unsafe_bin_names() {
    let temp = temp_test_dir(".test_single_pkg_");
    let site_only = temp.path().join("site-only");
    std::fs::create_dir_all(&site_only).unwrap();
    std::fs::write(
        site_only.join("package.json"),
        r#"{"name":"opencode-ai","version":"1.0.0","homepage":"https://opencode.ai/docs/en","bin":{"opencode":"x.js"}}"#,
    )
    .unwrap();
    let found = super::custom_paths::scan_custom_dir(&site_only);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].repository_url, None, "site homepage is not a repo");
    assert_eq!(found[0].cli_command.as_deref(), Some("opencode"));
    assert_eq!(found[0].source_kind, Some(SourceKind::CustomDir));

    let unsafe_bin = temp.path().join("unsafe-bin");
    std::fs::create_dir_all(&unsafe_bin).unwrap();
    std::fs::write(
        unsafe_bin.join("package.json"),
        r#"{"name":"evil","repository":"github:a/b","bin":{"x & calc":"x.js"}}"#,
    )
    .unwrap();
    let found = super::custom_paths::scan_custom_dir(&unsafe_bin);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].cli_command, None);
    assert_eq!(found[0].repository_url.as_deref(), Some("a/b"));
}

#[test]
fn scan_custom_dir_reads_desktop_entries_in_app_subdirs() {
    let temp = temp_test_dir(".test_desktop_subdir_");
    let parent = temp.path().join("Apps");
    let app = parent.join("motrix-portable");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("motrix"), b"bin").unwrap();
    std::fs::write(
        app.join("motrix.desktop"),
        "[Desktop Entry]\nType=Application\nName=Motrix\nX-AppImage-Version=1.8.19\nExec=motrix %U\n",
    )
    .unwrap();
    let other = parent.join("Other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("Other.exe"), b"fake").unwrap();

    let found = super::custom_paths::scan_custom_dir(&parent);
    let motrix = found
        .iter()
        .find(|a| a.display_name == "Motrix")
        .expect("desktop entry recognised");
    assert_eq!(motrix.display_version, "1.8.19");
    assert_eq!(
        motrix.display_icon.as_deref(),
        Some(app.join("motrix").to_string_lossy().as_ref())
    );
}

#[cfg(unix)]
#[test]
fn custom_directory_does_not_import_from_linked_directories() {
    let temp = temp_test_dir(".scan-links-");
    let inside = temp.path().join("inside");
    let outside = temp.path().join("outside");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("OnlyOutside.exe"), []).unwrap();
    std::os::unix::fs::symlink(&outside, inside.join("linked")).unwrap();
    std::fs::write(inside.join("Inside.AppImage"), []).unwrap();
    let apps = super::custom_paths::scan_custom_dir(&inside);
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].display_name, "Inside");
}

#[test]
fn crowded_custom_directory_stops_at_the_entry_budget() {
    let dir = temp_test_dir(".scan-crowded-");
    for i in 0..(super::scan_io::DIR_LIMIT + 7) {
        std::fs::write(dir.path().join(format!("app{i}.AppImage")), []).unwrap();
    }
    assert_eq!(
        super::custom_paths::scan_custom_dir(dir.path()).len(),
        super::scan_io::DIR_LIMIT
    );
}

/// 没有创建符号链接的权限时返回 `false`（Windows 未开启开发者模式的普通用户）。
fn link_file(target: &std::path::Path, link: &std::path::Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    match made {
        Ok(()) => true,
        Err(e) if cfg!(windows) && e.raw_os_error() == Some(1314) => {
            eprintln!("skipped: this user may not create symbolic links");
            false
        }
        Err(e) => panic!("{e}"),
    }
}

/// 目录链接，Windows 上是不需要权限的 junction。
fn link_dir(target: &std::path::Path, link: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap()
        .status
        .success());
}

#[test]
fn a_link_in_the_shared_directory_is_listed_with_its_own_path_and_real_version() {
    let temp = temp_test_dir(".test_shared_links_");
    let root = temp.path();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let release = |version: &str| {
        let dir = root
            .join("releases")
            .join(format!("{version}-x86_64-pc-windows-msvc"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("demo.exe"), b"fake").unwrap();
        dir
    };
    // bin/demo.exe -> current/demo.exe, current -> releases/<version>
    let current = root.join("current");
    link_dir(&release("0.180.0"), &current);
    let link = bin.join("demo.exe");
    if !link_file(&current.join("demo.exe"), &link) {
        return;
    }

    let links = super::custom_paths::scan_shared_links(&bin);
    assert_eq!(links.len(), 1);
    let app = &links[0];
    assert_eq!(app.display_name, "demo");
    assert_eq!(app.display_version, "0.180.0");
    assert_eq!(app.source_kind, Some(SourceKind::SharedDir));
    // The program path names one version and disappears with it.
    assert_eq!(app.install_location.as_deref(), link.to_str());
    assert_eq!(app.display_icon.as_deref(), link.to_str());
    assert!(app.link_target.as_deref().unwrap().contains("0.180.0"));
    assert!(super::custom_paths::scan_shared_dir(&bin).is_empty());

    // The program's own updater switches `current` to a new release.
    #[cfg(windows)]
    std::fs::remove_dir(&current).unwrap();
    #[cfg(unix)]
    std::fs::remove_file(&current).unwrap();
    assert_eq!(super::linked::resolve(&link), None, "broken link");
    assert!(super::custom_paths::scan_shared_links(&bin).is_empty());
    link_dir(&release("0.181.0"), &current);
    assert_eq!(super::linked::resolve(&link).unwrap().version, "0.181.0");

    // A second name for the same program is not another app.
    assert!(link_file(
        &current.join("demo.exe"),
        &bin.join("demo-next.exe")
    ));
    let names: Vec<_> = super::custom_paths::scan_shared_links(&bin)
        .into_iter()
        .map(|app| app.display_name)
        .collect();
    assert_eq!(names, ["demo"]);

    // Listed once when another source already holds the program itself.
    let sources = |dirs: &[std::path::PathBuf]| {
        AppScanner::scan_all_sources(None, Some(&bin), dirs)
            .into_iter()
            .filter(|app| {
                app.display_icon
                    .as_deref()
                    .is_some_and(|icon| icon.starts_with(root.to_str().unwrap()))
            })
            .map(|app| app.source_kind.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(sources(&[]), [SourceKind::SharedDir]);
    let folder = std::fs::canonicalize(&current).unwrap();
    let folder = yezi_model::path_utils::strip_verbatim_drive(folder);
    assert_eq!(sources(&[folder]), [SourceKind::CustomDir]);
}

#[test]
fn links_to_anything_but_an_independent_program_are_ignored() {
    let temp = temp_test_dir(".test_shared_link_targets_");
    let root = temp.path();
    let bin = root.join("bin");
    let package = root.join("node_modules").join("tool").join("bin");
    for dir in [&bin, &package] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for file in [
        root.join("notes.txt"),
        root.join("run.cmd"),
        package.join("tool.exe"),
        bin.join("local.exe"),
    ] {
        std::fs::write(file, b"fake").unwrap();
    }
    for (name, target) in [
        ("notes.exe", root.join("notes.txt")),
        ("run.exe", root.join("run.cmd")),
        ("tool.exe", package.join("tool.exe")),
        ("gone.exe", root.join("gone.exe")),
        ("nas.exe", r"\\nas\tools\nas.exe".into()),
    ] {
        if !link_file(&target, &bin.join(name)) {
            return;
        }
    }
    let links = super::custom_paths::scan_shared_links(&bin);
    assert!(links.is_empty(), "{links:?}");

    // A link to a neighbour is the neighbour.
    assert!(link_file(&bin.join("local.exe"), &bin.join("loc.exe")));
    let all = AppScanner::scan_all_sources(None, Some(&bin), &[]);
    let found: Vec<_> = all
        .iter()
        .filter(|app| ["local", "loc"].contains(&app.display_name.as_str()))
        .map(|app| (app.display_name.as_str(), app.link_target.is_some()))
        .collect();
    assert_eq!(found, [("local", false)]);
}
