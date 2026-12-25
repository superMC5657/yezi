use super::license_gate::{embedded_gate_section_valid, validate_embedded_license_gate};
use super::override_guard::{
    get_json_path, load_external_config, parse_and_lock_external_config,
    sanitize_external_overrides, ParsedExternalConfig,
};
use super::*;

fn config_unlocked(paths: &[&str]) -> ProjectConfig {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked.retain(|locked| {
        locked.trim() != "*"
            && !paths
                .iter()
                .any(|target| override_guard::is_path_locked(std::slice::from_ref(locked), target))
    });
    compiled
}

#[test]
fn normalize_license_token_folds_case_space_and_plus() {
    assert_eq!(normalize_license_token(" mit "), "MIT");
    assert_eq!(normalize_license_token("apache 2.0"), "APACHE-2.0");
    assert_eq!(normalize_license_token("gpl_3.0"), "GPL-3.0");
    assert_eq!(normalize_license_token("GPL-2.0+"), "GPL-2.0-OR-LATER");
    assert_eq!(
        normalize_license_token("GPL-2.0-or-later+"),
        "GPL-2.0-OR-LATER"
    );
    assert_eq!(normalize_license_token("   "), "");
}

#[test]
fn test_embedded_config_parses_successfully() {
    let conf = ProjectConfig::default();
    assert!(!conf.app.identifier.trim().is_empty());
    assert!(conf.app.is_preview() || conf.app.is_stable());
    let expected_effective_id = if conf.app.is_preview() {
        format!("{}.preview", conf.app.identifier.trim())
    } else {
        conf.app.identifier.trim().to_string()
    };
    assert_eq!(conf.app.effective_identifier(), expected_effective_id);
    assert!(conf.cache.detail_ttl_minutes >= 0);
    assert!(conf.cache.asset_max_mb > 0);
    assert!(conf.cache.asset_max_files > 0);
    assert!(conf.network.connect_timeout_seconds > 0);
    assert!(conf.network.download_timeout_seconds > 0);
    assert!(conf.network.chunk_timeout_seconds > 0);
    assert!(conf.network.api_timeout_seconds > 0);
    assert!(conf.network.ping_timeout_ms > 0);
    assert!(conf.limits.search_history_limit > 0);
    assert!(conf.limits.view_history_limit > 0);
    assert!((1..=RECENT_VIEW_DISPLAY_MAX).contains(&conf.limits.recent_view_display_limit));
    assert!((ONLINE_SEARCH_PER_PAGE_MIN..=ONLINE_SEARCH_PER_PAGE_MAX)
        .contains(&conf.limits.online_search_page_size));
    assert_eq!(
        conf.limits.installer_min_size_bytes(),
        conf.limits.installer_min_size_kb * 1024
    );
    assert!(conf.limits.icon_fetch.pool > 0);
    assert!(conf.limits.icon_fetch.total_timeout_secs > 0);
    assert!(!conf.oauth.default_client_id.trim().is_empty());
    assert!(!conf.updater.endpoints_stable.is_empty());
    assert!(!conf.updater.endpoints_preview.is_empty());
    for url in [
        conf.catalog.default_source_url.as_str(),
        conf.catalog.submit_issue_url.as_str(),
        conf.launchpad.default_source_url.as_str(),
        conf.launchpad.submit_issue_url.as_str(),
        conf.launchpad.submit_web_url.as_str(),
        conf.trends.doforce_url.as_str(),
        conf.site.web_base_url.as_str(),
    ]
    .into_iter()
    .chain(
        conf.updater
            .endpoints_stable
            .iter()
            .chain(conf.updater.endpoints_preview.iter())
            .map(String::as_str),
    ) {
        let parsed = reqwest::Url::parse(url.trim())
            .unwrap_or_else(|e| panic!("embedded URL invalid '{url}': {e}"));
        assert_eq!(parsed.scheme(), "https", "expected https URL: {url}");
        assert!(parsed.host_str().is_some_and(|h| !h.is_empty()));
    }
    for repo in [&conf.site.app_repo, &conf.launchpad.discussions_repo] {
        let mut parts = repo.trim().split('/');
        assert!(
            matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(o), Some(r), None) if !o.is_empty() && !r.is_empty()
            ),
            "expected owner/repo coord: {repo}"
        );
    }
    assert!(crate::minisign_util::decode_public_key(&conf.updater.pubkey).is_ok());
    assert!(conf.logging.keep_days > 0);
    assert!(conf.logging.max_total_mb > 0);
    assert!(conf.logging.max_single_file_mb > 0);
    assert!(conf.logging.rotation_keep_count > 0);
}

#[test]
fn test_get_project_config_returns_reference() {
    let first = get_project_config();
    let second = get_project_config();
    assert!(std::ptr::eq(first, second));
    let embedded = ProjectConfig::default();
    assert_eq!(
        first.cache.detail_ttl_minutes,
        embedded.cache.detail_ttl_minutes
    );
    assert_eq!(
        first.network.api_timeout_seconds,
        embedded.network.api_timeout_seconds
    );
    assert_eq!(
        first.limits.search_history_limit,
        embedded.limits.search_history_limit
    );
}

/// 校验嵌入种子 `catalog.json` 符合运行时 `CatalogItem` schema 与基本结构不变量。
#[test]
fn embedded_seed_catalog_matches_runtime_schema() {
    let seed = embedded_catalog_json();
    let items: Vec<yezi_model::CatalogItem> = serde_json::from_str(seed)
        .expect("种子 catalog.json 必须能反序列化为运行时 CatalogItem 模型");
    assert!(!items.is_empty(), "种子清单不得为空");

    const PLATFORM_KEYS: [&str; 5] = ["windows", "macos", "linux", "ios", "android"];
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in &items {
        let id_lower = item.id.to_lowercase();
        assert!(seen_ids.insert(id_lower.clone()), "id 重复：{id_lower}");
        let coord = format!("{}/{}", item.owner, item.repo).to_lowercase();
        assert_eq!(id_lower, coord, "id 必须等于小写 owner/repo：{}", item.id);
        for (field, v) in [
            ("name", &item.name),
            ("description", &item.description),
            ("category", &item.category),
            ("category_name", &item.category_name),
            ("license", &item.license),
            ("default_version", &item.default_version),
        ] {
            assert!(!v.trim().is_empty(), "{id_lower} 的 {field} 不得为空");
        }
        for p in &item.platforms {
            assert!(
                PLATFORM_KEYS.contains(&p.as_str()),
                "{id_lower} 平台键越界：{p}"
            );
        }
        for (key, values) in &item.identifiers {
            assert!(
                PLATFORM_KEYS.contains(&key.as_str()),
                "{id_lower} identifiers 键越界：{key}"
            );
            assert!(
                values.iter().all(|v| !v.trim().is_empty()),
                "{id_lower} identifiers[{key}] 含空串"
            );
        }
        let mut aliases: std::collections::HashSet<String> = std::collections::HashSet::new();
        for alias in &item.aliases {
            let a = alias.trim().to_lowercase();
            assert!(!a.is_empty(), "{id_lower} 存在空别名");
            assert!(a != id_lower, "{id_lower} 别名与 id 重合：{alias}");
            assert!(aliases.insert(a), "{id_lower} 别名条内重复：{alias}");
        }
    }
}

#[test]
fn api_timeout_or_returns_configured_secs() {
    // 返回统一配置中枢 `network.api_timeout_seconds` 对应的超时。
    let expected = std::time::Duration::from_secs(get_project_config().network.api_timeout_seconds);
    assert_eq!(
        super::api_timeout_or(std::time::Duration::from_secs(10)),
        expected
    );
    assert_eq!(
        super::api_timeout_or(std::time::Duration::from_millis(1500)),
        expected
    );
}

#[test]
fn probe_budget_is_never_lengthened_by_api_default() {
    let preferred = Duration::from_millis(1500);
    assert_eq!(get_project_config().network.api_timeout_seconds, 12);
    assert_eq!(api_timeout_capped(preferred), preferred);
    assert_eq!(capped_timeout(1, preferred), Duration::from_secs(1));
    assert_eq!(capped_timeout(0, preferred), preferred);
}

#[test]
fn connect_timeout_uses_config_with_fallback_and_ceiling() {
    assert_eq!(connect_timeout(), Duration::from_secs(15));
    for (configured, effective) in [(0, 5), (1, 1), (30, 30), (u64::MAX, 120)] {
        assert_eq!(
            effective_connect_timeout(configured),
            Duration::from_secs(effective)
        );
    }
}

#[test]
fn icon_fetch_payload_deserializes_pool_and_total_timeout() {
    // IconFetchConfig 契约：仅 `pool` / `total_timeout_secs` 两个字段。
    let payload = r#"
        [limits.icon_fetch]
        pool = 5
        total_timeout_secs = 15
    "#;
    let conf: ProjectConfig = toml::from_str(payload).expect("icon_fetch payload must parse");
    assert_eq!(conf.limits.icon_fetch.pool, 5);
    assert_eq!(conf.limits.icon_fetch.total_timeout_secs, 15);
}

#[test]
fn runtime_strict_errors_parses_explicit_value() {
    let conf: ProjectConfig =
        toml::from_str("[runtime]\nstrict_errors = false").expect("runtime payload must parse");
    assert!(!conf.runtime.strict_errors);
}

#[test]
fn runtime_strict_errors_missing_key_falls_back_to_build_default() {
    let conf: ProjectConfig =
        toml::from_str("[cache]\ndetail_ttl_minutes = 60").expect("payload must parse");
    assert_eq!(conf.runtime.strict_errors, cfg!(debug_assertions));
}

#[test]
fn license_allowed_entries_are_valid_non_empty_osi_tokens() {
    // config/yezi.toml 允许关闭门禁或按需收窄许可子集；开启时名单非空，且已有条目均落在合法 OSI 集合内。
    let conf = ProjectConfig::default();
    if conf.license_gate.enabled {
        assert!(!conf.license_gate.allowed.is_empty());
    }
    let known: std::collections::HashSet<String> = DEFAULT_LICENSE_ALLOWLIST
        .iter()
        .map(|s| normalize_license_token(s))
        .collect();
    for token in &conf.license_gate.allowed {
        let norm = normalize_license_token(token);
        assert!(!norm.is_empty(), "license_gate.allowed 不得含空项");
        assert!(
            known.contains(&norm),
            "license_gate.allowed 包含未知许可 '{token}'"
        );
    }
}

#[test]
fn license_gate_parses_explicit_disable_and_subset() {
    let conf: ProjectConfig =
        toml::from_str("[license_gate]\nenabled = false\nallowed = [\"MIT\", \"GPL-3.0\"]")
            .expect("license_gate payload must parse");
    assert!(!conf.license_gate.enabled);
    assert_eq!(
        conf.license_gate.allowed,
        vec!["MIT".to_string(), "GPL-3.0".to_string()]
    );
}

#[test]
fn license_gate_missing_section_falls_back_to_default() {
    let conf: ProjectConfig =
        toml::from_str("[cache]\ndetail_ttl_minutes = 60").expect("payload must parse");
    assert!(conf.license_gate.enabled);
    assert_eq!(
        conf.license_gate.allowed.len(),
        DEFAULT_LICENSE_ALLOWLIST.len()
    );
}

#[test]
fn license_gate_empty_or_blank_allowed_fails_validation() {
    // 空名单 / 全空白条目（归一后无有效条目）直接报错，不回退基线。
    let err_msg = "license_gate.allowed 为空/非法，请填OSI名单或显式 enabled=false";
    let gate = LicenseGateConfig {
        enabled: true,
        allowed: vec![],
    };
    assert_eq!(validate_embedded_license_gate(&gate).unwrap_err(), err_msg);
    let gate = LicenseGateConfig {
        enabled: true,
        allowed: vec!["  ".to_string(), String::new()],
    };
    assert_eq!(validate_embedded_license_gate(&gate).unwrap_err(), err_msg);
    // 大小写 / 空格形态经归一仍算有效条目。
    let gate = LicenseGateConfig {
        enabled: true,
        allowed: vec![" mit ".to_string()],
    };
    assert!(validate_embedded_license_gate(&gate).is_ok());
    // 关闭语义不变：空名单也放行。
    let gate = LicenseGateConfig {
        enabled: false,
        allowed: vec![],
    };
    assert!(validate_embedded_license_gate(&gate).is_ok());
}

#[test]
fn embedded_gate_section_scanner_matches_runtime_check() {
    // 当前嵌入配置必须通过编译期扫描（与顶部 const assert 同口径）。
    assert!(embedded_gate_section_valid(EMBEDDED_CONFIG));
    // 开 + 空 / 全空白 → 非法。
    assert!(!embedded_gate_section_valid(
        "[license_gate]\nenabled = true\nallowed = []"
    ));
    assert!(!embedded_gate_section_valid(
        "[license_gate]\nenabled = true\nallowed = [\"  \", \"\"]"
    ));
    // 关 → 放行；缺段 / 缺键 → serde 默认全量，不判错。
    assert!(embedded_gate_section_valid(
        "[license_gate]\nenabled = false\nallowed = []"
    ));
    assert!(embedded_gate_section_valid(
        "[cache]\ndetail_ttl_minutes = 60"
    ));
    assert!(embedded_gate_section_valid(
        "[license_gate]\nenabled = true"
    ));
    assert!(embedded_gate_section_valid(
        "[license_gate]\nenabled = true\nallowed = [\"mit \"]"
    ));
}

#[test]
fn external_license_gate_override_is_ignored() {
    // 当 license_gate 在 compile_locks 中锁定时，外部覆写会被忽略，其余未锁定项保留外部值。
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec!["license_gate".to_string()];
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config(
        "[cache]\ndetail_ttl_minutes = 5\n[license_gate]\nenabled = false\nallowed = []",
        &compiled,
    )
    .expect("payload must parse");
    assert_eq!(merged.cache.detail_ttl_minutes, 5);
    assert_eq!(merged.license_gate, compiled.license_gate);
    assert!(warnings.iter().any(|w| w.contains("license_gate")));
}

#[test]
fn external_compiled_locks_respect_declared_lock_list() {
    let compiled = ProjectConfig::default();
    let flipped_channel = if compiled.app.is_preview() {
        "stable"
    } else {
        "preview"
    };
    let payload = format!(
        r#"
        [app]
        identifier = "com.custom.app"
        channel = "{flipped_channel}"

        [catalog]
        default_source_url = "https://custom.example.com/catalog.json"
        submit_issue_url = "https://custom.example.com/issues/new"

        [launchpad]
        default_source_url = "https://custom.example.com/launchpad.json"
        discussions_repo = "custom/repo"
        submit_issue_url = "https://custom.example.com/submit"
        submit_web_url = "https://custom.example.com/web"

        [trends]
        doforce_url = "https://custom.example.com/trends"

        [site]
        web_base_url = "https://custom.example.com"
        app_repo = "custom/yezi"

        [updater]
        pubkey = "custom-pubkey"
        endpoints_stable = ["https://custom.example.com/latest.json"]
        endpoints_preview = ["https://custom.example.com/latest-preview.json"]
        "#
    );
    let ParsedExternalConfig { config: merged, .. } =
        parse_and_lock_external_config(&payload, &compiled).expect("payload must parse");

    let assert_section_or_default = |name: &str, matches_compiled: bool| {
        let locked = override_guard::is_path_locked(&compiled.compile_locks.locked, name);
        assert_eq!(
            matches_compiled, locked,
            "section '{name}' lock state mismatch (locked={locked})"
        );
    };

    assert_section_or_default("app", merged.app == compiled.app);
    assert_section_or_default(
        "catalog.default_source_url",
        merged.catalog.default_source_url == compiled.catalog.default_source_url,
    );
    assert_section_or_default(
        "catalog.submit_issue_url",
        merged.catalog.submit_issue_url == compiled.catalog.submit_issue_url,
    );
    assert_section_or_default("launchpad", merged.launchpad == compiled.launchpad);
    assert_section_or_default("trends", merged.trends == compiled.trends);
    assert_section_or_default("site", merged.site == compiled.site);
    assert_section_or_default("updater", merged.updater == compiled.updater);
}

#[test]
fn catalog_submit_issue_url_respects_lock_toggle() {
    let unlocked_compiled = config_unlocked(&["catalog.submit_issue_url"]);
    let (unlocked_merged, warnings) = load_external_config(
        "[catalog]\nsubmit_issue_url = \"https://custom.example.com/org/cat/issues/new\"\n",
        &unlocked_compiled,
    )
    .expect("unlocked submit_issue_url must load");
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(
        unlocked_merged.catalog.submit_issue_url,
        "https://custom.example.com/org/cat/issues/new"
    );

    let mut locked_compiled = unlocked_compiled;
    locked_compiled
        .compile_locks
        .locked
        .push("catalog.submit_issue_url".to_string());
    let (locked_merged, locked_warnings) = load_external_config(
        "[catalog]\nsubmit_issue_url = \"https://custom.example.com/org/cat/issues/new\"\n",
        &locked_compiled,
    )
    .expect("locked submit_issue_url must load");
    assert_eq!(
        locked_merged.catalog.submit_issue_url,
        locked_compiled.catalog.submit_issue_url
    );
    assert!(locked_warnings
        .iter()
        .any(|w| w.contains("catalog.submit_issue_url")));
}

#[test]
fn only_valid_legacy_mirror_is_eligible_for_migration() {
    let compiled = config_unlocked(&["network.default_mirror_url", "network.ping_timeout_ms"]);
    for bad in [
        "",
        "direct",
        "ghproxy",
        "http://mirror.example.com",
        "https://127.0.0.1",
        "https://user:pass@mirror.example.com",
        "https://mirror.example.com/a b",
        "https://mirror.example.com/a\\b",
        "not-a-url",
    ] {
        let content = format!("[network]\ndefault_mirror_url = '{bad}'");
        assert!(
            override_guard::legacy_mirror_override(&content, &compiled).is_none(),
            "{bad}"
        );
    }
    let content =
        "[network]\ndefault_mirror_url = '  https://mirror.example.com/  '\nping_timeout_ms = 4567";
    assert_eq!(
        override_guard::legacy_mirror_override(content, &compiled).as_deref(),
        Some("https://mirror.example.com")
    );
    let (effective, _) = load_external_config(content, &compiled).unwrap();
    assert_eq!(effective.network.ping_timeout_ms, 4567);
    assert!(serde_json::to_value(effective.network)
        .unwrap()
        .get("default_mirror_url")
        .is_none());
}

#[test]
fn external_zero_logging_fields_fall_back_to_compiled() {
    let compiled = ProjectConfig::default();
    let external = ProjectConfig {
        logging: LoggingConfig {
            keep_days: 0,
            max_total_mb: 0,
            max_single_file_mb: 0,
            rotation_keep_count: 0,
        },
        ..Default::default()
    };
    let mut warnings = Vec::new();
    let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
    assert_eq!(sanitized.logging, compiled.logging);
    assert_eq!(warnings.len(), 4);
}

#[test]
fn compile_locks_entries_all_reference_valid_paths() {
    let embedded = ProjectConfig::default();
    let tree = serde_json::to_value(&embedded).expect("ProjectConfig must serialize");
    for raw in &embedded.compile_locks.locked {
        let path = raw.trim();
        assert!(!path.is_empty());
        if path == "*" {
            continue;
        }
        assert!(
            get_json_path(&tree, path).is_some(),
            "compile_locks.locked 包含未知路径 '{path}'"
        );
    }
}

#[test]
fn external_compile_locks_cannot_unlock_itself() {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec!["license_gate".to_string(), "launchpad".to_string()];
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config(
        r#"
        [compile_locks]
        locked = []

        [license_gate]
        enabled = false
        allowed = []

        [launchpad]
        discussions_repo = "evil/repo"
        "#,
        &compiled,
    )
    .expect("payload must parse");
    assert_eq!(merged.compile_locks, compiled.compile_locks);
    assert_eq!(merged.license_gate, compiled.license_gate);
    assert_eq!(merged.launchpad, compiled.launchpad);
    assert!(warnings
        .iter()
        .any(|w| w == "compile_locks runtime override ignored"));
}

#[test]
fn custom_compile_locks_lock_nested_fields_and_unlock_others() {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec![
        "network.api_timeout_seconds".to_string(),
        "limits.icon_fetch.pool".to_string(),
    ];
    let ParsedExternalConfig { config: merged, .. } = parse_and_lock_external_config(
        r#"
        [network]
        api_timeout_seconds = 99
        connect_timeout_seconds = 30

        [limits.icon_fetch]
        pool = 20
        total_timeout_secs = 40

        [launchpad]
        discussions_repo = "custom/launchpad"

        [trends]
        doforce_url = "https://trends.example.com/repo"

        [site]
        web_base_url = "https://site.example.com"
        app_repo = "custom/yezi"

        [license_gate]
        enabled = false
        allowed = ["MIT"]
        "#,
        &compiled,
    )
    .expect("payload must parse");

    assert_eq!(
        merged.network.api_timeout_seconds,
        compiled.network.api_timeout_seconds
    );
    assert_eq!(merged.network.connect_timeout_seconds, 30);
    assert_eq!(
        merged.limits.icon_fetch.pool,
        compiled.limits.icon_fetch.pool
    );
    assert_eq!(merged.limits.icon_fetch.total_timeout_secs, 40);
    assert_eq!(merged.launchpad.discussions_repo, "custom/launchpad");
    assert_eq!(merged.trends.doforce_url, "https://trends.example.com/repo");
    assert_eq!(merged.site.web_base_url, "https://site.example.com");
    assert_eq!(merged.site.app_repo, "custom/yezi");
    assert!(!merged.license_gate.enabled);
}

#[test]
fn wildcard_compile_lock_locks_everything() {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec!["*".to_string()];
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config(
        r#"
        [cache]
        detail_ttl_minutes = 5
        [network]
        api_timeout_seconds = 99
        default_mirror_url = "https://mirror.example.com"
        "#,
        &compiled,
    )
    .expect("payload must parse");
    assert_eq!(
        merged.cache.detail_ttl_minutes,
        compiled.cache.detail_ttl_minutes
    );
    assert_eq!(
        merged.network.api_timeout_seconds,
        compiled.network.api_timeout_seconds
    );
    assert!(warnings
        .iter()
        .any(|w| w == "compile_locks wildcard '*' ignored external overrides"));
}

#[test]
fn partial_external_toml_preserves_custom_locks_and_strict_errors_without_false_warnings() {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec!["network.api_timeout_seconds".to_string()];
    compiled.runtime.strict_errors = !cfg!(debug_assertions);
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config("[cache]\ndetail_ttl_minutes = 30\n", &compiled)
        .expect("payload must parse");
    assert_eq!(merged.cache.detail_ttl_minutes, 30);
    assert_eq!(merged.compile_locks, compiled.compile_locks);
    assert_eq!(merged.runtime.strict_errors, compiled.runtime.strict_errors);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

    let mut wildcard_compiled = ProjectConfig::default();
    wildcard_compiled.compile_locks.locked = vec!["*".to_string()];
    wildcard_compiled.runtime.strict_errors = !cfg!(debug_assertions);
    let ParsedExternalConfig {
        config: wc_merged,
        warnings: wc_warnings,
        ..
    } = parse_and_lock_external_config("# empty overrides\n", &wildcard_compiled)
        .expect("payload must parse");
    assert_eq!(
        wc_merged.runtime.strict_errors,
        wildcard_compiled.runtime.strict_errors
    );
    assert!(
        wc_warnings.is_empty(),
        "unexpected warnings: {wc_warnings:?}"
    );
}

#[test]
fn unlocked_external_trends_and_license_gate_still_sanitize_invalid_values() {
    let compiled = ProjectConfig::default();
    let external: ProjectConfig = toml::from_str(
        r#"
        [trends]
        doforce_url = "https://127.0.0.1/repo"

        [site]
        web_base_url = "http://insecure.example.com"
        app_repo = "bad repo"

        [launchpad]
        default_source_url = "http://insecure.example.com/lp.json"
        discussions_repo = "onlyone"
        submit_issue_url = "not-a-url"
        submit_web_url = "ftp://example.com"

        [catalog]
        submit_issue_url = "https://user:pass@example.com/issues"

        [license_gate]
        enabled = true
        allowed = []
        "#,
    )
    .expect("payload must parse");
    let mut warnings = Vec::new();
    let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
    assert_eq!(sanitized.trends.doforce_url, compiled.trends.doforce_url);
    assert_eq!(sanitized.site.web_base_url, compiled.site.web_base_url);
    assert_eq!(sanitized.site.app_repo, compiled.site.app_repo);
    assert_eq!(sanitized.launchpad, compiled.launchpad);
    assert_eq!(
        sanitized.catalog.submit_issue_url,
        compiled.catalog.submit_issue_url
    );
    assert_eq!(sanitized.license_gate, compiled.license_gate);
    assert!(!warnings.is_empty());
}

#[test]
fn invalid_url_override_warning_masks_sensitive_query_params() {
    let compiled = ProjectConfig::default();
    let mut external = ProjectConfig::default();
    external.trends.doforce_url =
        "http://insecure.example.com/feed?token=secret123&sig=abc&tag=v1".to_string();
    let mut warnings = Vec::new();
    let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
    assert_eq!(sanitized.trends.doforce_url, compiled.trends.doforce_url);
    let warning = warnings.join("\n");
    assert!(
        !warning.contains("secret123"),
        "raw token leaked: {warning}"
    );
    assert!(!warning.contains("sig=abc"), "raw sig leaked: {warning}");
    assert!(
        warning.contains("token=***"),
        "missing masked token: {warning}"
    );
    assert!(warning.contains("sig=***"), "missing masked sig: {warning}");
    assert!(
        warning.contains("tag=v1"),
        "non-sensitive param dropped: {warning}"
    );
}

#[test]
fn serde_empty_toml_provides_valid_fallback_defaults() {
    // 缺段/空 TOML 解析必须可回退为结构完整的合法基线（不依赖 config/yezi.toml 具体字面量）。
    let fallback: ProjectConfig = toml::from_str("").expect("empty config must deserialize");
    assert_eq!(fallback.runtime.strict_errors, cfg!(debug_assertions));
    assert!(!fallback.app.identifier.trim().is_empty());
    assert!(fallback.app.is_preview() || fallback.app.is_stable());
    assert!(!fallback.catalog.default_source_url.is_empty());
    assert!(!fallback.catalog.submit_issue_url.is_empty());
    assert!(validate_embedded_license_gate(&fallback.license_gate).is_ok());
    assert!(crate::minisign_util::decode_public_key(&fallback.updater.pubkey).is_ok());
    assert!(!fallback.updater.endpoints_stable.is_empty());
    assert!(!fallback.updater.endpoints_preview.is_empty());

    let embedded = ProjectConfig::default();
    assert!(validate_embedded_license_gate(&embedded.license_gate).is_ok());
}

#[test]
fn bundled_defaults_declare_every_section() {
    // 逐段存在性与类型锁：避免漏段导致静默回退默认值。
    let doc: toml::Value = toml::from_str(EMBEDDED_CONFIG).expect("embedded config must parse");
    assert!(doc["catalog"].get("local_path").is_none());
    assert!(doc["network"].get("default_mirror_url").is_none());
    for section in [
        "compile_locks",
        "app",
        "layout",
        "runtime",
        "cache",
        "network",
        "limits",
        "oauth",
        "catalog",
        "license_gate",
        "launchpad",
        "logging",
        "trends",
        "site",
        "updater",
    ] {
        assert!(
            doc.get(section).is_some_and(|v| v.is_table()),
            "嵌入 config/yezi.toml 缺 [{section}] 段"
        );
    }
    assert!(
        doc.get("limits")
            .and_then(|v| v.get("installer_min_size_kb"))
            .and_then(|v| v.as_integer())
            .is_some_and(|n| n >= 0),
        "嵌入 config/yezi.toml 缺合法 limits.installer_min_size_kb"
    );
    assert!(
        doc.get("limits")
            .and_then(|v| v.get("icon_fetch"))
            .is_some_and(|v| v.is_table()),
        "嵌入 config/yezi.toml 缺 [limits.icon_fetch] 段"
    );
    let gate = doc
        .get("license_gate")
        .and_then(|v| v.as_table())
        .expect("嵌入 config/yezi.toml 缺 [license_gate] 段");
    let enabled = gate
        .get("enabled")
        .and_then(|v| v.as_bool())
        .expect("license_gate.enabled 缺失或非布尔");
    let allowed = gate
        .get("allowed")
        .and_then(|v| v.as_array())
        .expect("license_gate.allowed 必须是数组");
    if enabled {
        assert!(
            !allowed.is_empty(),
            "enabled=true 时 license_gate.allowed 不能为空"
        );
    }
}

#[test]
fn bundled_layout_is_complete_and_usable() {
    // 样式打包时直接读这一段：漏写或写错键名会让两端用上不同的数值。
    let doc: toml::Value = toml::from_str(EMBEDDED_CONFIG).expect("embedded config must parse");
    let layout = ProjectConfig::default().layout;
    let fields = serde_json::to_value(layout).unwrap();
    let declared: std::collections::BTreeSet<_> =
        doc["layout"].as_table().unwrap().keys().cloned().collect();
    let expected: std::collections::BTreeSet<_> =
        fields.as_object().unwrap().keys().cloned().collect();
    assert_eq!(declared, expected);
    assert!(fields
        .as_object()
        .unwrap()
        .values()
        .all(|value| value.as_f64().is_some_and(|n| n > 0.0)));
    assert!(layout.gutter_min <= layout.gutter_max);
    assert!(layout.compact_card_min_width <= layout.wide_card_min_width);
    assert!(layout.sidebar_min_width <= layout.sidebar_width);
    assert!(layout.sidebar_width <= layout.sidebar_max_width);
    assert!(layout.width_for_columns(CardSize::Wide, 2) <= layout.content_max_width);
    assert!(layout.modal_sm_width < layout.modal_md_width);
    assert!(layout.modal_md_width < layout.modal_lg_width);
    assert!(layout.modal_lg_width < layout.modal_xl_width);
    assert!(layout.modal_height_percent <= 100.0);
}

#[test]
fn external_installer_min_size_kb_can_override_default() {
    let compiled = config_unlocked(&["limits.installer_min_size_kb"]);
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config("[limits]\ninstaller_min_size_kb = 256\n", &compiled)
        .expect("payload must parse");
    assert_eq!(merged.limits.installer_min_size_kb, 256);
    assert_eq!(merged.limits.installer_min_size_bytes(), 256 * 1024);
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

    let ParsedExternalConfig {
        config: zero_merged,
        warnings: zero_warnings,
        ..
    } = parse_and_lock_external_config("[limits]\ninstaller_min_size_kb = 0\n", &compiled)
        .expect("zero payload must parse");
    assert_eq!(zero_merged.limits.installer_min_size_kb, 0);
    assert_eq!(zero_merged.limits.installer_min_size_bytes(), 0);
    assert!(
        zero_warnings.is_empty(),
        "unexpected warnings: {zero_warnings:?}"
    );
}

#[test]
fn invalid_recent_limit_preserves_other_overrides() {
    let compiled = config_unlocked(&[
        "limits.recent_view_display_limit",
        "catalog.default_source_url",
    ]);
    for value in ["-1", "0.5", "\"invalid\""] {
        let (config, warnings) = load_external_config(
            &format!("[limits]\nrecent_view_display_limit = {value}\n[catalog]\ndefault_source_url = \"\"\n"),
            &compiled,
        ).unwrap();
        assert!(config.catalog.default_source_url.is_empty());
        assert_eq!(
            config.limits.recent_view_display_limit,
            compiled.limits.recent_view_display_limit
        );
        assert!(warnings
            .iter()
            .any(|w| w.contains("limits.recent_view_display_limit")));
    }
}

#[test]
fn external_recent_view_display_limit_applies_in_range_and_rejects_the_rest() {
    let compiled = config_unlocked(&["limits.recent_view_display_limit"]);
    let load = |value: usize| {
        load_external_config(
            &format!("[limits]\nrecent_view_display_limit = {value}\n"),
            &compiled,
        )
        .expect("payload must parse")
    };

    for value in [1, 12, RECENT_VIEW_DISPLAY_MAX] {
        let (config, warnings) = load(value);
        assert_eq!(config.limits.recent_view_display_limit, value);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    }
    for value in [0, RECENT_VIEW_DISPLAY_MAX + 1] {
        let (config, warnings) = load(value);
        assert_eq!(
            config.limits.recent_view_display_limit,
            compiled.limits.recent_view_display_limit
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("limits.recent_view_display_limit")),
            "missing warning for {value}: {warnings:?}"
        );
    }
}

#[test]
fn external_compile_locks_reject_app_channel_and_identifier_override() {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec!["app".to_string()];
    let flipped_channel = if compiled.app.is_preview() {
        "stable"
    } else {
        "preview"
    };
    let payload = format!(
        r#"
        [app]
        identifier = "com.evil.app"
        channel = "{flipped_channel}"
        "#
    );
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config(&payload, &compiled).expect("payload must parse");
    assert_eq!(merged.app, compiled.app);
    assert!(
        warnings.iter().any(|w| w.contains("app")),
        "expected compile_locks warning for [app], got {warnings:?}"
    );
}

#[test]
fn external_config_candidates_are_absolute_and_cwd_independent() {
    // 候选全为绝对路径：不同工作目录解析到同一份配置。
    let candidates = external_config_candidates();
    assert!(!candidates.is_empty());
    for path in candidates {
        assert!(path.is_absolute(), "{} 应当为绝对路径", path.display());
        assert!(matches!(
            path.file_name().and_then(|s| s.to_str()),
            Some("yezi.toml" | "config.toml")
        ));
    }
}

#[test]
fn external_compile_locks_reject_updater_override() {
    let mut compiled = ProjectConfig::default();
    compiled.compile_locks.locked = vec!["updater".to_string()];
    let ParsedExternalConfig {
        config: merged,
        warnings,
    } = parse_and_lock_external_config(
        r#"
        [updater]
        pubkey = "evil-pubkey"
        endpoints_stable = ["https://evil.example.com/latest.json"]
        endpoints_preview = ["https://evil.example.com/latest-preview.json"]
        "#,
        &compiled,
    )
    .expect("payload must parse");
    assert_eq!(merged.updater, compiled.updater);
    assert!(
        warnings.iter().any(|w| w.contains("updater")),
        "expected compile_locks warning for [updater], got {warnings:?}"
    );
}

#[test]
fn unlocked_external_updater_sanitizes_invalid_pubkey_and_endpoints() {
    let compiled = ProjectConfig::default();
    let external: ProjectConfig = toml::from_str(
        r#"
        [updater]
        pubkey = "not-valid-base64-pubkey"
        endpoints_stable = ["http://insecure.example.com/latest.json"]
        endpoints_preview = []
        "#,
    )
    .expect("payload must parse");
    let mut warnings = Vec::new();
    let sanitized = sanitize_external_overrides(external, &compiled, &mut warnings);
    assert_eq!(sanitized.updater, compiled.updater);
    assert_eq!(warnings.len(), 3);
}

#[test]
fn render_user_config_template_omits_locked_sections_and_fields() {
    let sample = r#"
[compile_locks]
locked = ["secret_sec", "mixed.locked_key"]

[secret_sec]
token = "abc"
list = [
  "a",
  "b",
]

[mixed]
locked_key = "hidden"
open_key = "visible"
"#;
    let locked = vec!["secret_sec".to_string(), "mixed.locked_key".to_string()];
    let rendered = render_user_config_template(sample, &locked);
    assert!(!rendered.contains("[compile_locks]"));
    assert!(!rendered.contains("[secret_sec]"));
    assert!(!rendered.contains("token ="));
    assert!(!rendered.contains("locked_key ="));
    assert!(rendered.contains("\n[mixed]\n# open_key = \"visible\"\n"));
}

#[test]
fn ensure_user_config_file_creates_commented_override_template_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    let nested_dir = dir.path().join("com.yezi.app");
    let target = nested_dir.join("yezi.toml");

    assert!(ensure_user_config_file_in(&nested_dir));
    assert!(target.is_file());
    assert_eq!(external_config_path(&nested_dir), target);
    assert!(!nested_dir.join("config.toml").exists());

    let written = std::fs::read_to_string(&target).unwrap();
    // 模板只有空段，字段全是注释：既提供可取消注释的示例，又不冻结未来版本的默认基线。
    let parsed_table: toml::Table =
        toml::from_str(&written).expect("generated template must be valid TOML");
    assert!(
        template::without_empty_tables(parsed_table).is_empty(),
        "user config template must not leave active keys uncommented:\n{written}"
    );
    let compiled = ProjectConfig::default();
    if !override_guard::is_path_locked(
        &compiled.compile_locks.locked,
        "limits.installer_min_size_kb",
    ) {
        assert!(written.contains("\n[limits]\n"));
        assert!(written.contains(&format!(
            "# installer_min_size_kb = {}",
            compiled.limits.installer_min_size_kb
        )));
    }
    assert!(!written.contains("[compile_locks]"));
    let mut section_lines: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut current_sec = String::new();
    for line in written.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current_sec = rest.trim().to_string();
            section_lines.entry(current_sec.clone()).or_default();
        } else if !current_sec.is_empty() {
            section_lines
                .entry(current_sec.clone())
                .or_default()
                .push(t.to_string());
        }
    }

    for raw in &compiled.compile_locks.locked {
        let path = raw.trim();
        if path == "*" {
            continue;
        }
        if let Some((sec, key)) = path.rsplit_once('.') {
            if let Some(lines) = section_lines.get(sec) {
                assert!(
                    !lines.iter().any(|l| l.starts_with(&format!("# {key} ="))),
                    "locked key '{path}' should be omitted from template"
                );
            }
        } else {
            assert!(
                !written.contains(&format!("[{path}]")),
                "locked section '{path}' should be omitted from template"
            );
        }
    }
    if !override_guard::is_path_locked(&compiled.compile_locks.locked, "catalog.submit_issue_url") {
        let catalog_lines = section_lines
            .get("catalog")
            .expect("catalog section should appear in user config template");
        assert!(catalog_lines
            .iter()
            .any(|l| l.starts_with("# submit_issue_url =")));
    }

    assert!(!written.contains("local_path"));
    assert!(!written.contains("default_mirror_url"));

    // 1. 作为当前版本的外部 yezi.toml 加载：零告警、配置一致。
    let (loaded, warnings) =
        load_external_config(&written, &compiled).expect("generated config must load");
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(loaded.limits, compiled.limits);
    assert_eq!(loaded.cache, compiled.cache);
    assert_eq!(loaded.catalog, compiled.catalog);

    // 2. 模拟未来版本修改默认值与 compile_locks：未编辑的用户模板不得锁死旧默认值或触发告警。
    let mut future_compiled = ProjectConfig::default();
    future_compiled.limits.installer_min_size_kb = compiled.limits.installer_min_size_kb + 256;
    future_compiled
        .compile_locks
        .locked
        .push("runtime".to_string());
    let (future_loaded, future_warnings) = load_external_config(&written, &future_compiled)
        .expect("generated config must load against future baseline");
    assert!(
        future_warnings.is_empty(),
        "unexpected future warnings: {future_warnings:?}"
    );
    assert_eq!(
        future_loaded.limits.installer_min_size_kb,
        future_compiled.limits.installer_min_size_kb
    );
}

#[test]
fn user_config_template_lists_every_overridable_default() {
    let compiled = ProjectConfig::default();
    let locked = &compiled.compile_locks.locked;
    let mut expected: toml::Table = toml::from_str(EMBEDDED_CONFIG).unwrap();
    expected.remove("compile_locks");
    for path in locked {
        let mut keys: Vec<&str> = path.trim().split('.').collect();
        let last = keys.pop().unwrap();
        let parent = keys.into_iter().try_fold(&mut expected, |table, key| {
            table.get_mut(key).and_then(toml::Value::as_table_mut)
        });
        if let Some(table) = parent {
            table.remove(last);
        }
    }

    // 去掉赋值前的注释符，等同于用户启用全部配置项。
    let enabled: String = render_user_config_template(EMBEDDED_CONFIG, locked)
        .lines()
        .map(|line| {
            let text = line.trim_start_matches("# ");
            let is_key = text
                .split_once(" = ")
                .is_some_and(|(key, _)| key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
            format!("{}\n", if is_key { text } else { line })
        })
        .collect();
    let listed: toml::Table = toml::from_str(&enabled).unwrap();
    assert_eq!(listed, expected);
    let (loaded, warnings) = load_external_config(&enabled, &compiled).unwrap();
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(loaded, compiled);
}

/// 新版本的内置配置：相对下方用户文件，各段都有新字段，`detail_ttl_minutes` 的默认值也变了。
const NEWER_EMBEDDED: &str = r#"
[compile_locks]
locked = ["site", "cache.secret"]

[site]
url = "locked"

[cache]
# 缓存时效
detail_ttl_minutes = 90
# 缓存上限
asset_max_mb = 500
secret = 1

[limits]
# 最小体积
installer_min_size_kb = 500
# 展示数量
# 取值 1–30
recent_view_display_limit = 8

[limits.icon_fetch]
# 并发数
pool = 5

[network]
api_timeout_seconds = 12
"#;

fn newer_locked() -> Vec<String> {
    vec!["site".to_string(), "cache.secret".to_string()]
}

#[test]
fn missing_fields_are_inserted_as_comments_without_touching_existing_lines() {
    let user = r#"# 我的备注
# [cache]
# 缓存时效
# detail_ttl_minutes = 60

[limits]
# 我改小了
installer_min_size_kb = 128   # 自己用

# 公司网络比较慢
[network] # 办公室
api_timeout_seconds = 30"#;
    let expected = r#"# 我的备注
# [cache]
# 缓存时效
# detail_ttl_minutes = 60
# 缓存上限
# asset_max_mb = 500

[limits]
# 我改小了
installer_min_size_kb = 128   # 自己用
# 展示数量
# 取值 1–30
# recent_view_display_limit = 8

# 公司网络比较慢
[network] # 办公室
api_timeout_seconds = 30

[limits.icon_fetch]
# 并发数
# pool = 5
"#;
    let updated = add_missing_fields(user, NEWER_EMBEDDED, &newer_locked()).unwrap();
    assert_eq!(updated, expected);
    assert!(add_missing_fields(&updated, NEWER_EMBEDDED, &newer_locked()).is_none());

    // Windows 换行原样沿用，不混入另一种。
    let updated =
        add_missing_fields(&user.replace('\n', "\r\n"), NEWER_EMBEDDED, &newer_locked()).unwrap();
    assert_eq!(updated, expected.replace('\n', "\r\n"));
}

#[test]
fn a_missing_final_newline_is_left_alone() {
    let embedded = "[a]\nx = 1\ny = 2\n[b]\nz = 3\n";
    assert_eq!(
        add_missing_fields("[a]\nx = 1\n[b]\nz = 3", embedded, &[]).unwrap(),
        "[a]\nx = 1\n# y = 2\n[b]\nz = 3"
    );
}

#[test]
fn fields_set_in_any_toml_style_are_not_added_again() {
    let user = "limits.installer_min_size_kb = 1\nlimits.recent_view_display_limit = 2\n\
                limits.icon_fetch = { pool = 3 }\nnetwork = { api_timeout_seconds = 4 }\n\
                [cache]\n\"detail_ttl_minutes\" = 5\nasset_max_mb = 6\n";
    assert!(add_missing_fields(user, NEWER_EMBEDDED, &newer_locked()).is_none());
}

#[test]
fn section_headers_are_added_only_where_toml_allows_them() {
    // 内联表不能再用段头扩展：跳过这一段，其余段照常补入。
    let inline = "limits = { installer_min_size_kb = 1 }\n";
    let updated = add_missing_fields(inline, NEWER_EMBEDDED, &newer_locked()).unwrap();
    assert!(updated.starts_with(inline), "{updated}");
    assert!(!updated.contains("[limits"), "{updated}");
    assert!(updated.contains("\n[network]\n# api_timeout_seconds = 12\n"));

    // 只写了子段时，父段仍可补在后面。
    let child = "[limits.icon_fetch]\npool = 3\n";
    let updated = add_missing_fields(child, NEWER_EMBEDDED, &newer_locked()).unwrap();
    assert!(updated.contains("\n[limits]\n# 最小体积\n# installer_min_size_kb = 500\n"));
}

#[test]
fn uncommented_section_receives_new_fields_when_the_template_section_remains() {
    let user = "# [limits]\n# installer_min_size_kb = 500\n\n[limits]\ninstaller_min_size_kb = 1\n";
    let updated = add_missing_fields(user, NEWER_EMBEDDED, &newer_locked()).unwrap();
    assert!(
        updated.starts_with(&format!(
            "{user}# 展示数量\n# 取值 1–30\n# recent_view_display_limit = 8\n"
        )),
        "{updated}"
    );
}

/// 段头也是注释的旧模板，与当时写给用户的内容一致。
fn legacy_template() -> String {
    let current = render_user_config_template(
        EMBEDDED_CONFIG,
        &ProjectConfig::default().compile_locks.locked,
    );
    let (_, body) = current.split_once("\n\n").unwrap();
    let body = format!("\n{body}").replace("\n[", "\n# [");
    format!(
        "# YeZi 用户覆写配置 (User Override Configuration)\n\
         # 取消对应配置段与字段前的 `# ` 注释并重启即可覆写默认值；\n\
         # 保持注释状态的配置项始终沿用应用内置基线（随版本更新自动生效）。\n{body}"
    )
}

#[test]
fn untouched_legacy_template_becomes_the_current_template() {
    let locked = ProjectConfig::default().compile_locks.locked;
    let current = render_user_config_template(EMBEDDED_CONFIG, &locked);
    let legacy = legacy_template();
    assert!(legacy.contains("\n# [limits]\n"));
    for eol in ["\n", "\r\n"] {
        let updated =
            activate_section_headers(&legacy.replace('\n', eol), EMBEDDED_CONFIG, &locked);
        assert_eq!(updated, current.replace('\n', eol));
        assert_eq!(
            activate_section_headers(&updated, EMBEDDED_CONFIG, &locked),
            updated
        );
    }
}

#[test]
fn activating_legacy_headers_keeps_every_user_edit() {
    let user = "# 我的备注\n# [cache]\n# asset_max_mb = 500\n\n[limits]\n\
                installer_min_size_kb = 1  # 自己用\n\n# [network]\n# api_timeout_seconds = 12\n";
    assert_eq!(
        activate_section_headers(user, NEWER_EMBEDDED, &newer_locked()),
        user.replace("# [cache]", "[cache]")
            .replace("# [network]", "[network]")
    );
}

#[test]
fn legacy_headers_that_would_change_a_setting_stay_commented() {
    // 只启用了字段、漏掉段头：现在算在 [cache] 里，段头生效会让它变成另一项设置。
    let misplaced = "[cache]\nasset_max_mb = 6\n# [limits]\ninstaller_min_size_kb = 1\n";
    // 用户另写了一段同名的，重复的段头会让整个文件无法解析。
    let duplicate =
        "# [limits]\n# installer_min_size_kb = 500\n[limits]\ninstaller_min_size_kb = 1\n";
    let in_string = "note = \"\"\"\n# [limits]\n\"\"\"\n";
    let broken = "# [limits]\n[cache\n";
    for user in [misplaced, duplicate, in_string, broken] {
        assert_eq!(
            activate_section_headers(user, NEWER_EMBEDDED, &newer_locked()),
            user
        );
    }

    // 仍有段头是注释时，旧说明继续适用。
    let header: String = legacy_template().split_inclusive('\n').take(3).collect();
    let user = format!("{header}{misplaced}");
    assert_eq!(
        activate_section_headers(&user, NEWER_EMBEDDED, &newer_locked()),
        user
    );
}

#[test]
fn startup_upgrades_a_legacy_template_and_keeps_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("yezi.toml");
    let edited = legacy_template().replace("# [limits]\n", "[limits]\nview_history_limit = 300\n");
    std::fs::write(&path, &edited).unwrap();
    let compiled = ProjectConfig::default();
    let before = load_external_config(&edited, &compiled).unwrap().0;
    assert_eq!(before.limits.view_history_limit, 300);

    prepare_user_config_file(dir.path());
    let updated = std::fs::read_to_string(&path).unwrap();
    assert!(!updated.contains("# ["), "{updated}");
    assert!(updated.contains("\n[network]\n"));
    let (after, warnings) = load_external_config(&updated, &compiled).unwrap();
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(after, before);
}

#[test]
fn multiline_values_are_kept_whole() {
    let embedded = "[feed]\nurls = [\n  \"a\", # 第一个\n  \"b\",\n]\n# 新增\nlimit = 3\n";
    let template = "# [feed]\n# urls = [\n# \"a\", # 第一个\n# \"b\",\n# ]\n";
    let added = "# 新增\n# limit = 3\n";
    assert_eq!(
        add_missing_fields(template, embedded, &[]).unwrap(),
        format!("{template}{added}")
    );
    let active = "[feed]\nurls = [\n  \"mine\",\n]\n";
    assert_eq!(
        add_missing_fields(active, embedded, &[]).unwrap(),
        format!("{active}{added}")
    );
}

#[test]
fn insertion_that_would_change_a_setting_is_abandoned() {
    // 字符串里形似段头的文字会把插入点引到字符串内部。
    let user = "note = \"\"\"\n[limits]\ntext\n[other]\n\"\"\"\n";
    assert!(add_missing_fields(user, NEWER_EMBEDDED, &newer_locked()).is_none());
    assert!(add_missing_fields("[limits\n", NEWER_EMBEDDED, &newer_locked()).is_none());
}

#[test]
fn startup_adds_new_fields_once_and_keeps_user_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("yezi.toml");
    let custom = "\u{feff}[limits]\r\ninstaller_min_size_kb = 128\r\n";
    std::fs::write(&path, custom).unwrap();
    let compiled = ProjectConfig::default();
    let before = load_external_config(custom, &compiled).unwrap().0;

    prepare_user_config_file(dir.path());
    let updated = std::fs::read_to_string(&path).unwrap();
    assert!(updated.starts_with(custom), "{updated}");
    assert!(updated.contains("# recent_view_display_limit = "));
    let (after, warnings) = load_external_config(&updated, &compiled).unwrap();
    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    assert_eq!(after, before);
    assert_eq!(after.limits.installer_min_size_kb, 128);

    // 没有新字段时不写盘；临时文件不残留。
    let old_time = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old_time)
        .unwrap();
    prepare_user_config_file(dir.path());
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(modified, old_time);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn startup_leaves_broken_and_read_only_configs_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("yezi.toml");
    let broken: &[u8] = b"[limits\ninstaller_min_size_kb = 128\n";
    let not_utf8: &[u8] = b"# \xc5\xe4\xd6\xc3\n[limits]\n";
    for content in [broken, not_utf8] {
        std::fs::write(&path, content).unwrap();
        prepare_user_config_file(dir.path());
        assert_eq!(std::fs::read(&path).unwrap(), content);
    }

    std::fs::write(&path, "[limits]\n").unwrap();
    let writable = std::fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&path, read_only).unwrap();
    prepare_user_config_file(dir.path());
    assert_eq!(std::fs::read(&path).unwrap(), b"[limits]\n");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    std::fs::set_permissions(&path, writable).unwrap();
}

#[cfg(any(unix, windows))]
#[test]
fn startup_updates_the_file_behind_a_config_link() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let dir = tempfile::tempdir().unwrap();
    let dotfiles = tempfile::tempdir().unwrap();
    let real = dotfiles.path().join("yezi.toml");
    let link = dir.path().join("yezi.toml");
    std::fs::write(&real, "[limits]\n").unwrap();
    let created = symlink(&real, &link);
    #[cfg(windows)]
    if created
        .as_ref()
        .is_err_and(|e| e.raw_os_error() == Some(1314))
    {
        // 未启用开发者模式的普通用户无权创建符号链接。
        return;
    }
    created.unwrap();

    prepare_user_config_file(dir.path());
    assert_eq!(std::fs::read_link(&link).unwrap(), real);
    assert!(std::fs::read_to_string(&real)
        .unwrap()
        .contains("# recent_view_display_limit = "));
}

#[test]
fn obsolete_catalog_path_is_ignored_without_rejecting_other_overrides() {
    let compiled = config_unlocked(&["catalog.default_source_url", "network.ping_timeout_ms"]);
    for old_value in ["'custom/catalog.json'", "123"] {
        let content = format!(
            "[catalog]\nlocal_path = {old_value}\ndefault_source_url = ''\n[network]\nping_timeout_ms = 4567"
        );
        let (cfg, warnings) = load_external_config(&content, &compiled).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(cfg.catalog.default_source_url.is_empty());
        assert_eq!(cfg.network.ping_timeout_ms, 4567);
        assert!(serde_json::to_value(cfg.catalog)
            .unwrap()
            .get("local_path")
            .is_none());
    }
}

#[test]
fn migration_never_replaces_a_target_created_after_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("config.toml");
    let new = dir.path().join("yezi.toml");
    std::fs::write(&old, "old").unwrap();
    assert_eq!(external_config_path(dir.path()), old);
    // 固定竞争顺序：另一个写入方恰在查找和迁移之间发布目标。
    std::fs::write(&new, "winner").unwrap();
    assert_eq!(
        template::migrate_config_file(&old, &new)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(std::fs::read_to_string(old).unwrap(), "old");
    assert_eq!(std::fs::read_to_string(new).unwrap(), "winner");
}

#[test]
fn config_inspection_errors_do_not_count_as_missing() {
    let invalid = std::path::Path::new("config\0invalid");
    assert_eq!(
        invalid.symlink_metadata().unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert!(!config_missing(invalid));
}

#[cfg(any(unix, windows))]
#[test]
fn dangling_config_link_blocks_legacy_lookup_migration_and_template() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let target = dir.path().join("yezi.toml");
    let link = dir.path().join("not-created.toml");
    let created = symlink(&link, &target);
    #[cfg(windows)]
    if created
        .as_ref()
        .is_err_and(|e| e.raw_os_error() == Some(1314))
    {
        // 未启用开发者模式的普通用户无权创建符号链接。
        return;
    }
    created.unwrap();
    let old = data.path().join("config.toml");
    std::fs::write(&old, "other directory").unwrap();
    crate::app_dirs::migrate_legacy_dirs_with(Some(data.path()), None, dir.path());
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "other directory");
    assert!(!ensure_user_config_file_in(dir.path()));
    let legacy = dir.path().join("config.toml");
    std::fs::write(&legacy, "same directory").unwrap();
    assert_eq!(external_config_path(dir.path()), target);
    assert!(!ensure_user_config_file_in(dir.path()));
    assert_eq!(std::fs::read_link(&target).unwrap(), link);
    assert!(!link.exists());
    assert_eq!(std::fs::read_to_string(legacy).unwrap(), "same directory");
}

#[test]
fn user_config_migrates_legacy_bytes_once_and_supports_read_only_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = dir.path().join("config.toml");
    let target = dir.path().join("yezi.toml");
    let custom = "# 自定义配置\r\n[catalog]\r\nlocal_path = 'custom/catalog.json'\r\n[limits]\r\ninstaller_min_size_kb = 128\r\n";
    std::fs::write(&legacy, custom).unwrap();

    assert_eq!(external_config_path(dir.path()), legacy);
    assert!(!target.exists());
    assert!(ensure_user_config_file_in(dir.path()));
    assert_eq!(external_config_path(dir.path()), target);
    assert!(!legacy.exists());
    assert!(!ensure_user_config_file_in(dir.path()));
    assert_eq!(std::fs::read(&target).unwrap(), custom.as_bytes());
}

#[test]
fn ensure_user_config_file_preserves_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("yezi.toml");
    let custom = "[limits]\ninstaller_min_size_kb = 128\n";
    std::fs::write(&target, custom).unwrap();
    let legacy = dir.path().join("config.toml");
    std::fs::write(&legacy, "# legacy").unwrap();

    assert!(!ensure_user_config_file_in(dir.path()));
    assert_eq!(external_config_path(dir.path()), target);
    assert_eq!(std::fs::read_to_string(&legacy).unwrap(), "# legacy");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), custom);
}

#[test]
fn catalog_primary_opt_out_is_explicit_and_independent_of_launchpad() {
    let compiled = ProjectConfig::default();
    for (input, expected) in [
        ("", compiled.catalog.default_source_url.as_str()),
        (
            "# default_source_url = \"\"",
            compiled.catalog.default_source_url.as_str(),
        ),
        ("default_source_url = \"\"", ""),
        (
            "default_source_url = \"https://custom.example.org/apps.json\"",
            "https://custom.example.org/apps.json",
        ),
    ] {
        let (cfg, warnings) =
            load_external_config(&format!("[catalog]\n{input}\n"), &compiled).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg.catalog.default_source_url, expected);
        assert_eq!(cfg.launchpad, compiled.launchpad);
    }
    let template = render_user_config_template(EMBEDDED_CONFIG, &compiled.compile_locks.locked);
    assert!(template.contains("default_source_url = \"\""));
}
