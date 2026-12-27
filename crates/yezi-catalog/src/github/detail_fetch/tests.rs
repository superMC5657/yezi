#[tokio::test]
async fn test_checksum_manifest_fetch_via_unified_interface_degrades_to_empty() {
    // 校验拉取（硬超时，失败置空）：不可达 hostile 对端时返回空表，
    // 不阻塞详情、不 panic。
    // 平台过滤断言见 `detail_assets` 单源覆盖，此处只锁置空行为。
    let url = "http://127.0.0.1:9/x.sha256";
    let assets = [("x.sha256", url)];
    let client = reqwest::Client::new();
    let headers = reqwest::header::HeaderMap::new();
    let (map, _, _) = super::extract_checksums_map(
        &assets,
        &client,
        &headers,
        yezi_assets::TargetHost::current(),
    )
    .await;
    assert!(map.is_empty());
}

#[tokio::test]
async fn test_checksum_table_sends_clean_download_headers() {
    use crate::test_support::{serve, Reply};
    let hash = "b".repeat(64);
    let body = format!("{}  app.msi\n", hash);
    let server = serve(move |_| Reply::ok(body.clone())).await;
    let url = format!("{}/o/r/checksums.sha256", server.base);
    let assets = [("checksums.sha256", url.as_str())];
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let (map, _, _) =
        super::fetch_checksum_table(&assets, &client, false, yezi_assets::TargetHost::current())
            .await;
    assert_eq!(map.get("app.msi").map(String::as_str), Some(hash.as_str()));
    let req = server.requests().join("\n").to_ascii_lowercase();
    assert!(!req.contains("authorization:"), "{req}");
    assert!(!req.contains("if-none-match:"), "{req}");
    assert!(!req.contains("application/vnd.github"), "{req}");
}

#[tokio::test]
async fn test_checksum_manifest_fetched_from_original_url_never_mirrored() {
    use crate::test_support::{serve, Reply};
    assert_eq!(super::CHECKSUM_FETCH_TIMEOUT.as_secs(), 6);
    let hash = "a".repeat(64);
    let body = format!("{}  app.msi\n", hash);
    // 请求路径必须是资产原始路径（无镜像前缀改写）。
    let server = serve(move |req| {
        if req.starts_with("GET /o/r/checksums.sha256 ") {
            Reply::ok(body.clone())
        } else {
            Reply::ok("")
        }
    })
    .await;
    let url = format!("{}/o/r/checksums.sha256", server.base);
    let assets = [("checksums.sha256", url.as_str())];
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let headers = reqwest::header::HeaderMap::new();
    let (map, step, reason) = super::extract_checksums_map(
        &assets,
        &client,
        &headers,
        yezi_assets::TargetHost::current(),
    )
    .await;
    assert_eq!(
        map.get("app.msi").map(String::as_str),
        Some(hash.as_str()),
        "{step} {reason:?}"
    );
}

#[test]
fn test_parse_checksum_manifest_formats_and_hex_validation() {
    let h1 = "0123456789abcdef".repeat(4);
    let h2 = "ABCDEF0123456789".repeat(4);
    let h3 = "a".repeat(64);
    let h4 = "b".repeat(64);
    let h5 = "c".repeat(64);
    let bad_non_hex = "g".repeat(64);
    let bad_short = "a".repeat(63);
    let body = format!(
        "\u{feff}# comment line\n\
         {h1}  ./dist/win/app-setup.exe\n\
         {h2} *out\\sub\\My App Setup 1.0.msi\n\
         SHA256 (./pkg/Cool App.dmg) = {h3}\n\
         {bad_non_hex}  fake.exe\n\
         {bad_short}  short.exe\n\
         {h4}  \"Quoted Name 2.0.zip\"\n"
    );
    let mut map = std::collections::HashMap::new();
    super::parse_checksum_manifest(&body, None, &mut map);
    assert_eq!(
        map.get("app-setup.exe").map(String::as_str),
        Some(h1.as_str())
    );
    assert_eq!(
        map.get("My App Setup 1.0.msi").map(String::as_str),
        Some(h2.to_ascii_lowercase().as_str())
    );
    assert_eq!(
        map.get("Cool App.dmg").map(String::as_str),
        Some(h3.as_str())
    );
    assert_eq!(
        map.get("Quoted Name 2.0.zip").map(String::as_str),
        Some(h4.as_str())
    );
    assert!(
        !map.contains_key("fake.exe"),
        "non-hex 64 chars must be rejected"
    );
    assert!(
        !map.contains_key("short.exe"),
        "non-64-char hash must be rejected"
    );

    // 1-token 纯哈希 .sha256 推导目标文件名；无目标名时忽略 1-token 行
    let mut single_map = std::collections::HashMap::new();
    super::parse_checksum_manifest(&format!("  {h5}  \n"), None, &mut single_map);
    assert!(single_map.is_empty());
    super::parse_checksum_manifest(
        &format!("  {h5}  \n"),
        Some("tool-1.0.msi"),
        &mut single_map,
    );
    assert_eq!(
        single_map.get("tool-1.0.msi").map(String::as_str),
        Some(h5.as_str())
    );
}

#[tokio::test]
async fn test_extract_checksums_excludes_binaries_and_fetches_multiple_per_asset_sha256() {
    use crate::test_support::{serve, Reply};
    let h1 = "1".repeat(64);
    let h2 = "2".repeat(64);
    let h1_clone = h1.clone();
    let h2_clone = h2.clone();
    let server = serve(move |req| {
        if req.starts_with("GET /app-one.sha256 ") {
            // 1-token hash-only per-asset checksum
            Reply::ok(format!("{h1_clone}\n"))
        } else if req.starts_with("GET /app-two.sha256 ") {
            // 2-token with ./ prefix and spaces in filename
            Reply::ok(format!("{h2_clone}  *./release/My App Two.zip\n"))
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;

    let u_bin = format!("{}/sha256sum-win.exe", server.base);
    let u_zip = format!("{}/checksum-cli.zip", server.base);
    let u_sig = format!("{}/SHA256SUMS.asc", server.base);
    let u_one = format!("{}/app-one.sha256", server.base);
    let u_two = format!("{}/app-two.sha256", server.base);
    let assets = [
        ("sha256sum-win.exe", u_bin.as_str()),
        ("checksum-cli.zip", u_zip.as_str()),
        ("SHA256SUMS.asc", u_sig.as_str()),
        ("My App One.zip.sha256", u_one.as_str()),
        ("My App Two.zip.sha256", u_two.as_str()),
    ];
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let headers = reqwest::header::HeaderMap::new();
    let (map, step, reason) = super::extract_checksums_map(
        &assets,
        &client,
        &headers,
        yezi_assets::TargetHost::current(),
    )
    .await;
    assert_eq!(
        map.get("My App One.zip").map(String::as_str),
        Some(h1.as_str()),
        "{step} {reason:?}"
    );
    assert_eq!(
        map.get("My App Two.zip").map(String::as_str),
        Some(h2.as_str()),
        "{step} {reason:?}"
    );
    let reqs = server.requests().join("\n");
    assert!(!reqs.contains("sha256sum-win.exe"), "{reqs}");
    assert!(!reqs.contains("checksum-cli.zip"), "{reqs}");
    assert!(!reqs.contains("SHA256SUMS.asc"), "{reqs}");
}

#[tokio::test]
async fn test_extract_checksums_rejects_oversized_manifest_over_1mb() {
    use crate::test_support::{serve, Reply};
    let huge = vec![b'a'; super::MAX_CHECKSUM_BYTES + 128];
    let server = serve(move |_| Reply::ok(huge.clone())).await;
    let url = format!("{}/SHA256SUMS", server.base);
    let assets = [("SHA256SUMS", url.as_str())];
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let headers = reqwest::header::HeaderMap::new();
    let (map, step, reason) = super::extract_checksums_map(
        &assets,
        &client,
        &headers,
        yezi_assets::TargetHost::current(),
    )
    .await;
    assert!(map.is_empty());
    assert!(step.starts_with("chk:too_large"), "{step}");
    assert_eq!(reason.as_deref(), Some("exceeds_1mb"));
}

#[test]
fn test_resolve_detail_stats_license_unknown_sentinel() {
    // repo 无 license 且无收录兜底时显式 `unknown`（诚实未知，不伪装
    // 已验证开源）；repo spdx 优先，缺失回退收录库。
    let stats = super::resolve_detail_stats(None, None, "o", "r");
    assert_eq!(stats.license, "unknown");

    let repo_no_license = super::GitHubRepoResponse {
        name: None,
        full_name: None,
        html_url: None,
        description: None,
        stargazers_count: None,
        forks_count: None,
        language: None,
        license: Some(crate::github::models::GitHubLicense {
            name: None,
            key: None,
            spdx_id: None,
        }),
        homepage: None,
        default_branch: None,
        fork: None,
        archived: None,
        pushed_at: None,
        updated_at: None,
        private: None,
    };
    let stats = super::resolve_detail_stats(Some(&repo_no_license), None, "o", "r");
    assert_eq!(stats.license, "unknown");

    let bare_item = crate::github::models::CatalogItem {
        release_repo: None,
        id: "o/r".to_string(),
        name: "R".to_string(),
        owner: "o".to_string(),
        repo: "r".to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v0.1.0".to_string(),
        added_at: None,
        released_at: None,
        license: String::new(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: None,
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec![],
        identifiers: std::collections::HashMap::new(),
    };
    let stats = super::resolve_detail_stats(Some(&repo_no_license), Some(&bare_item), "o", "r");
    assert_eq!(stats.license, "unknown");

    let mut licensed = bare_item.clone();
    licensed.license = "MIT".to_string();
    let stats = super::resolve_detail_stats(Some(&repo_no_license), Some(&licensed), "o", "r");
    assert_eq!(stats.license, "MIT");

    let repo_mit = super::GitHubRepoResponse {
        license: Some(crate::github::models::GitHubLicense {
            name: None,
            key: Some("mit".to_string()),
            spdx_id: Some("MIT".to_string()),
        }),
        ..repo_no_license.clone()
    };
    let stats = super::resolve_detail_stats(Some(&repo_mit), None, "o", "r");
    assert_eq!(stats.license, "MIT");

    // NOASSERTION 时回退到合法 key（如 "mit" -> "MIT"）
    let repo_key_fallback = super::GitHubRepoResponse {
        license: Some(crate::github::models::GitHubLicense {
            name: None,
            key: Some("mit".to_string()),
            spdx_id: Some("NOASSERTION".to_string()),
        }),
        ..repo_no_license
    };
    let stats = super::resolve_detail_stats(Some(&repo_key_fallback), None, "o", "r");
    assert_eq!(stats.license, "MIT");
}

#[test]
fn test_normalize_http_homepage_keeps_web_urls_and_rejects_junk() {
    use super::normalize_http_homepage as n;
    assert_eq!(n("https://zed.dev").as_deref(), Some("https://zed.dev"));
    assert_eq!(n("http://gitup.co").as_deref(), Some("http://gitup.co"));
    assert_eq!(
        n("  HTTPS://Example.com/docs?x=1#top  ").as_deref(),
        Some("https://Example.com/docs?x=1#top")
    );
    assert_eq!(n("zed.dev").as_deref(), Some("https://zed.dev"));
    assert_eq!(
        n("www.7-zip.org/download.html").as_deref(),
        Some("https://www.7-zip.org/download.html")
    );
    for junk in [
        "",
        "   ",
        "None",
        "N/A",
        "TBD",
        "javascript:alert(1)",
        "mailto:a@b.com",
        "ftp://files.example.com",
        "data:text/html,hi",
        "https://user:pass@example.com",
        "https://example.com with space",
        "https://none",
        "git@github.com:o/r.git",
    ] {
        assert_eq!(n(junk), None, "{junk:?} must be rejected");
    }
}

#[test]
fn test_is_same_repo_homepage_matches_repo_page_variants_only() {
    use super::is_same_repo_homepage as same;
    for hp in [
        "https://github.com/BurntSushi/ripgrep",
        "https://github.com/burntsushi/ripgrep/",
        "http://www.github.com/BurntSushi/ripgrep.git",
        "https://github.com/BurntSushi/ripgrep#readme",
        "https://github.com/BurntSushi/ripgrep?tab=readme-ov-file",
        "https://github.com:443/BurntSushi//ripgrep///",
    ] {
        assert!(same(hp, "github.com", "BurntSushi", "ripgrep"), "{hp}");
    }
    assert!(same("https://github.com/o/r", "", "o", "r"));
    assert!(!same(
        "https://github.com/apps/desktop",
        "github.com",
        "desktop",
        "desktop"
    ));
    assert!(!same("https://github.com/o/r/wiki", "github.com", "o", "r"));
    assert!(!same(
        "https://gitlab.com/OpenMW/openmw",
        "github.com",
        "OpenMW",
        "openmw"
    ));
    assert!(!same("https://o.github.io/r", "github.com", "o", "r"));
    assert!(same(
        "https://git.example.com:8443/Org/App",
        "git.example.com:8443",
        "org",
        "app"
    ));
    assert!(!same(
        "https://git.example.com:9443/org/app",
        "git.example.com:8443",
        "org",
        "app"
    ));
    assert!(same(
        "https://codeberg.org/FreeTubeApp/FreeTube/",
        "https://codeberg.org/",
        "FreeTubeApp",
        "FreeTube"
    ));
}

#[test]
fn test_resolve_detail_stats_homepage_sanitizes_and_keeps_curated_external() {
    let repo_base = super::GitHubRepoResponse {
        name: None,
        full_name: None,
        html_url: None,
        description: None,
        stargazers_count: None,
        forks_count: None,
        language: None,
        license: None,
        homepage: None,
        default_branch: None,
        fork: None,
        archived: None,
        pushed_at: None,
        updated_at: None,
        private: None,
    };
    let item = crate::github::models::CatalogItem {
        release_repo: None,
        id: "OpenMW/openmw".to_string(),
        name: "OpenMW".to_string(),
        owner: "OpenMW".to_string(),
        repo: "openmw".to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "game".to_string(),
        category_name: "游戏".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v0.1.0".to_string(),
        added_at: None,
        released_at: None,
        license: "GPL-3.0".to_string(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: Some("https://gitlab.com/OpenMW/openmw".to_string()),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec![],
        identifiers: std::collections::HashMap::new(),
    };
    let stats_for = |hp: &str| {
        let repo = super::GitHubRepoResponse {
            homepage: Some(hp.to_string()),
            ..repo_base.clone()
        };
        super::resolve_detail_stats(Some(&repo), Some(&item), "OpenMW", "openmw").homepage
    };
    let curated = Some("https://gitlab.com/OpenMW/openmw".to_string());
    assert_eq!(stats_for("N/A"), curated);
    assert_eq!(stats_for("ftp://files.example.com"), curated);
    assert_eq!(stats_for("https://github.com/OpenMW/openmw"), curated);
    // 收录库已有独立官网时，优先取收录库而非远端官网
    assert_eq!(stats_for("HTTPS://openmw.org"), curated);

    // 收录库仅填仓库自链时，远端独立官网可回填展示
    let mut self_link_item = item.clone();
    self_link_item.homepage = Some("https://github.com/OpenMW/openmw".to_string());
    let repo_ext = super::GitHubRepoResponse {
        homepage: Some("HTTPS://openmw.org".to_string()),
        ..repo_base.clone()
    };
    assert_eq!(
        super::resolve_detail_stats(Some(&repo_ext), Some(&self_link_item), "OpenMW", "openmw")
            .homepage
            .as_deref(),
        Some("https://openmw.org")
    );

    // 无精校主页时仓库自链照常透出（前端判重负责隐藏）
    let repo_self = super::GitHubRepoResponse {
        homepage: Some("https://github.com/OpenMW/openmw".to_string()),
        ..repo_base
    };
    let stats = super::resolve_detail_stats(Some(&repo_self), None, "OpenMW", "openmw");
    assert_eq!(
        stats.homepage.as_deref(),
        Some("https://github.com/OpenMW/openmw")
    );
}

#[test]
fn test_resolve_detail_stats_prefers_catalog_concrete_license_over_repo() {
    let repo_mit = super::GitHubRepoResponse {
        name: None,
        full_name: None,
        html_url: None,
        description: None,
        stargazers_count: Some(500),
        forks_count: Some(20),
        language: None,
        license: Some(crate::github::models::GitHubLicense {
            name: None,
            key: Some("apache-2.0".to_string()),
            spdx_id: Some("Apache-2.0".to_string()),
        }),
        homepage: None,
        default_branch: None,
        fork: None,
        archived: None,
        pushed_at: None,
        updated_at: None,
        private: None,
    };
    let item = crate::github::models::CatalogItem {
        release_repo: None,
        id: "o/r".to_string(),
        name: "R".to_string(),
        owner: "o".to_string(),
        repo: "r".to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v0.1.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 10,
        forks: 1,
        is_verified: false,
        homepage: None,
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec![],
        identifiers: std::collections::HashMap::new(),
    };
    let stats = super::resolve_detail_stats(Some(&repo_mit), Some(&item), "o", "r");
    assert_eq!(stats.license, "MIT");
    assert_eq!(stats.stars, 500);
    assert_eq!(stats.forks, 20);

    // 收录库为占位协议时，由远端具体 SPDX 补齐
    let mut placeholder_item = item;
    placeholder_item.license = "OpenSource".to_string();
    let stats_placeholder =
        super::resolve_detail_stats(Some(&repo_mit), Some(&placeholder_item), "o", "r");
    assert_eq!(stats_placeholder.license, "Apache-2.0");
}

#[test]
fn test_repo_real_description_from_etag_filters_placeholder() {
    let db = crate::db::Database::open_in_memory().unwrap();
    // 无行时为 None
    assert!(super::repo_real_description_from_etag(&db, "o", "r").is_none());
    // 真值命中
    db.save_etag(
        "https://api.github.com/repos/o/r",
        "e1",
        r#"{"description": "Real desc"}"#,
        crate::github::http::now_secs(),
    )
    .unwrap();
    assert_eq!(
        super::repo_real_description_from_etag(&db, "o", "r").as_deref(),
        Some("Real desc")
    );
    // 占位 payload 视为无真值
    db.save_etag(
        "https://api.github.com/repos/p/q",
        "e2",
        r#"{"description": "GitHub 社区开源项目"}"#,
        crate::github::http::now_secs(),
    )
    .unwrap();
    assert!(super::repo_real_description_from_etag(&db, "p", "q").is_none());
    // 空 owner/repo 直接 None
    assert!(super::repo_real_description_from_etag(&db, "", "r").is_none());
}

#[test]
fn test_pick_detail_icon_with_level_preserves_l4_and_dual_l3_l4() {
    // 1. L2/L3 未命中，仅提取到 README Logo（哪怕经 clean_image_url 改写为 /HEAD/ 或外部图床），level 恒为 4。
    let res_l4 = crate::icons::pick_detail_icon_with_level(
        "",
        None,
        Some("https://raw.githubusercontent.com/owner/repo/HEAD/assets/logo.png".to_string()),
    );
    assert_eq!(
        res_l4.icon,
        "https://raw.githubusercontent.com/owner/repo/HEAD/assets/logo.png"
    );
    assert_eq!(res_l4.level, Some(4));
    assert_eq!(res_l4.extra_l4_url, None);

    // 2. L3（Git Trees）与 L4（README）同时命中：主展示为 L3（level=3），同时保留 extra_l4_url 供补齐备选槽。
    let res_dual = crate::icons::pick_detail_icon_with_level(
        "",
        Some((
            crate::icons::ProbeIconLevel::L3Trees,
            "https://raw.githubusercontent.com/owner/repo/main/res/icon.png".to_string(),
        )),
        Some("https://media.example.com/readme-banner-logo.png".to_string()),
    );
    assert_eq!(
        res_dual.icon,
        "https://raw.githubusercontent.com/owner/repo/main/res/icon.png"
    );
    assert_eq!(res_dual.level, Some(3));
    assert_eq!(
        res_dual.extra_l4_url.as_deref(),
        Some("https://media.example.com/readme-banner-logo.png")
    );
}

#[test]
fn test_heal_cached_detail_fixes_maccy_stale_and_304_preserves_concrete_license_and_zero_stars() {
    // 1. Stale 兜底自愈：旧库里被错标为 windows 的 Maccy.app.zip 应纠正为 macos 且保留 is_stale
    let mut stale_maccy = crate::models::AppDetail {
        release_target: None,
        release: None,
        core: crate::models::AppCore {
            id: "p0deje/maccy".to_string(),
            name: "Maccy".to_string(),
            description_en: None,
            owner: "p0deje".to_string(),
            repo: "Maccy".to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: "Clipboard manager".to_string(),
            stars: 100,
            forks: 10,
            license: "MIT".to_string(),
            latest_version: "v2.0.0".to_string(),
            is_verified: true,
            category: "tools".to_string(),
            category_name: "效率工具".to_string(),
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: None,
            platforms: vec!["windows".to_string()],
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
        changelog: String::new(),
        readme_markdown: "# Maccy".to_string(),
        readme_variants: None,
        releases: vec![crate::models::ReleaseAsset {
            upstream_id: None,
            name: "Maccy.app.zip".to_string(),
            download_url: "https://example.com/Maccy.app.zip".to_string(),
            size_bytes: 5_288_775,
            sha256: None,
            os: "windows".to_string(),
            arch: "universal".to_string(),
            kind: "portable_zip".to_string(),
            recommended: false,
            actions: None,
        }],
        cached_at: Some(12345),
        is_stale: Some(true),
        is_private: false,
    };
    crate::github::detail_assets::heal_cached_detail(&mut stale_maccy, None);
    assert_eq!(stale_maccy.releases[0].os, "macos");
    assert_eq!(stale_maccy.core.platforms, vec!["macos".to_string()]);
    assert_eq!(stale_maccy.is_stale, Some(true));
    assert_eq!(stale_maccy.cached_at, Some(12345));

    // 2. 304 刷新：收录库为 OpenSource 占位且远端 license=None 时保留缓存的 MIT；远端 stars=0 时不被旧值保留
    let mut cached = stale_maccy.clone();
    cached.is_stale = None;
    let placeholder_item = crate::github::models::CatalogItem {
        release_repo: None,
        id: "p0deje/maccy".to_string(),
        name: "Maccy".to_string(),
        owner: "p0deje".to_string(),
        repo: "Maccy".to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: String::new(),
        description_en: None,
        category: "tools".to_string(),
        category_name: "效率工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v2.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "OpenSource".to_string(),
        stars: 999,
        forks: 88,
        is_verified: true,
        homepage: None,
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec![],
        identifiers: std::collections::HashMap::new(),
    };
    let repo_zero = super::GitHubRepoResponse {
        name: None,
        full_name: None,
        html_url: None,
        description: None,
        stargazers_count: Some(0),
        forks_count: Some(0),
        language: None,
        license: None,
        homepage: None,
        default_branch: None,
        fork: None,
        archived: None,
        pushed_at: None,
        updated_at: None,
        private: None,
    };
    super::apply_304_repo_refresh(
        &mut cached,
        &repo_zero,
        Some(&placeholder_item),
        "p0deje",
        "Maccy",
    );
    assert_eq!(cached.core.license, "MIT");
    assert_eq!(cached.core.stars, 0);
    assert_eq!(cached.core.forks, 0);
}

#[test]
fn published_release_digest_requires_unique_name_and_agreement_with_manifest() {
    let sha = "ab".repeat(32);
    let release = |id: u64, name: &str| {
        serde_json::from_value::<super::GitHubAssetResponse>(
        serde_json::json!({"id":id,"name":name,"size":2_000_000,
            "browser_download_url":format!("https://github.com/acme/tool/releases/download/v1/{name}"),
            "digest":format!("sha256:{sha}")})).unwrap()
    };
    let assets = [
        release(1, "ok.zip"),
        release(2, "conflict.zip"),
        release(3, "duplicate.zip"),
        release(4, "duplicate.zip"),
        release(5, "raw-only.zip"),
    ];
    let sidecars = std::collections::HashMap::from([
        ("ok.zip".into(), sha.to_uppercase()),
        ("conflict.zip".into(), "cd".repeat(32)),
    ]);
    let projected = super::build_release_assets(
        &assets,
        &sidecars,
        "tool",
        yezi_assets::TargetHost::current(),
    );
    let names = projected
        .assets
        .iter()
        .map(|a| {
            assert_eq!(a.sha256.as_ref(), Some(&sha));
            a.name.as_str()
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        names,
        std::collections::BTreeSet::from(["ok.zip", "raw-only.zip"])
    );
}

#[tokio::test]
async fn checksum_network_fetch_uses_only_the_supplied_native_or_guest_capability() {
    use crate::test_support::{serve, Reply};
    use yezi_assets::{DetectedArch as A, DetectedOs as O, TargetHost};
    const EXE: &str = "tool-windows-x86.exe.sha256";
    const DMG: &str = "tool-darwin-x64.dmg.sha256";
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let digest = "b".repeat(64);
    let server = serve({
        let body = digest.clone();
        move |_| Reply::ok(body.clone())
    })
    .await;
    let exe_url = format!("{}/{EXE}", server.base);
    let dmg_url = format!("{}/{DMG}", server.base);
    let assets = [(EXE, exe_url.as_str()), (DMG, dmg_url.as_str())];
    let windows = TargetHost::new(O::Windows, A::X86_64);
    let mac = TargetHost::new(O::MacOS, A::Aarch64);
    for plain in [windows, mac] {
        assert!(super::fetch_checksum_table(&assets, &client, false, plain)
            .await
            .0
            .is_empty());
    }
    assert!(server.requests().is_empty());
    for (confirmed, chosen) in [
        (windows.with_confirmed_guest(A::X86), EXE),
        (mac.with_confirmed_guest(A::X86_64), DMG),
    ] {
        let actual = super::fetch_checksum_table(&assets, &client, false, confirmed)
            .await
            .0;
        assert_eq!(actual.len(), 1);
        assert_eq!(actual[chosen.strip_suffix(".sha256").unwrap()], digest);
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with(&format!("GET /{EXE} ")));
    assert!(requests[1].starts_with(&format!("GET /{DMG} ")));
}
