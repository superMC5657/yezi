use super::*;

pub(super) fn sample_item(id: &str) -> crate::github::CatalogItem {
    let (owner, repo) = id.split_once('/').unwrap_or(("o", id));
    crate::github::CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: "Feed App".to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v1.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: None,
        identifiers: std::collections::HashMap::new(),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: Vec::new(),
    }
}

#[test]
fn app_id_matches_shell_url_fixtures() {
    #[derive(serde::Deserialize)]
    struct Case {
        input: String,
        expected: String,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/canonical-repo-urls.json"
    ))
    .unwrap();
    for case in cases {
        assert_eq!(require_app_id(&case.expected).unwrap(), case.expected);
        assert_eq!(
            require_app_id(&case.input).unwrap(),
            case.expected,
            "{}",
            case.input
        );
    }
}

#[cfg(yezi_desktop)]
#[test]
fn test_select_best_asset() {
    let assets = vec![
        crate::models::ReleaseAsset {
            upstream_id: None,
            name: "app-macos.dmg".to_string(),
            download_url: "http://example.com/dmg".to_string(),
            size_bytes: 1000,
            sha256: None,
            os: "macos".to_string(),
            arch: "universal".to_string(),
            kind: "dmg".to_string(),
            recommended: false,
            actions: None,
        },
        crate::models::ReleaseAsset {
            upstream_id: None,
            name: "app-setup.exe".to_string(),
            download_url: "http://example.com/exe".to_string(),
            size_bytes: 1000,
            sha256: None,
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "setup_exe".to_string(),
            recommended: false,
            actions: None,
        },
        crate::models::ReleaseAsset {
            upstream_id: None,
            name: "app-linux.AppImage".to_string(),
            download_url: "http://example.com/appimage".to_string(),
            size_bytes: 1000,
            sha256: None,
            os: "linux".to_string(),
            arch: "x86_64".to_string(),
            kind: "appimage".to_string(),
            recommended: false,
            actions: None,
        },
    ];

    let selected = select_best_asset(&assets).unwrap();
    #[cfg(target_os = "windows")]
    assert_eq!(selected.os, "windows");
    #[cfg(target_os = "macos")]
    assert_eq!(selected.os, "macos");
    #[cfg(target_os = "linux")]
    assert_eq!(selected.os, "linux");
}

#[test]
fn test_select_best_asset_arch_priority() {
    let assets = vec![
        crate::models::ReleaseAsset {
            upstream_id: None,
            name: "rustdesk-1.4.9-aarch64.exe".to_string(),
            download_url: "http://example.com/aarch64".to_string(),
            size_bytes: 1000,
            sha256: None,
            os: "windows".to_string(),
            arch: "aarch64".to_string(),
            kind: "setup_exe".to_string(),
            recommended: false,
            actions: None,
        },
        crate::models::ReleaseAsset {
            upstream_id: None,
            name: "rustdesk-1.4.9-x86_64.msi".to_string(),
            download_url: "http://example.com/x86_64".to_string(),
            size_bytes: 1000,
            sha256: None,
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "msi".to_string(),
            recommended: false,
            actions: None,
        },
    ];

    let selected = select_best_asset(&assets);
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        let selected = selected.unwrap();
        assert_eq!(selected.name, "rustdesk-1.4.9-x86_64.msi");
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        assert!(
            selected.is_none(),
            "windows-only assets must never be selected on other platforms"
        );
    }
}
