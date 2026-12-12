//! 架构边界与契约守卫测试（ADR-0037）：
//! 1. 所有后端分层 Crate 严禁依赖 UI/壳层 crate（含 `package = ...` 改名与 `tauri*`/`gpui*` 前缀），
//!    且 `src/`、`tests/`、`build.rs` 与 `[features]` 严禁出现 `tauri` / `gpui` 条件编译分叉；
//! 2. 移动端通用底座（`yezi-model`、`yezi-assets`、`yezi-db`、`yezi-recommend`、`yezi-catalog`）
//!    经工作区传递依赖闭包校验，严禁引入被禁止的网络/异步/桌面专属依赖；
//! 3. 双端薄壳（`src-tauri` 与 `crates/yezi-gpui`）严禁在 `Cargo.toml` 中直接声明 `rusqlite`/`reqwest`
//!    或绕过 `yezi-core` 直连下层内部 Crate，且 `src-tauri/src/` 文件树受白名单锁死；
//! 4. 跨端核心 DTO 与 `CoreEvent` 线缆契约保持向后兼容（含穷举变体校验）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/yezi-core must live two levels under workspace root")
        .to_path_buf()
}

fn collect_dep_table(tbl: &toml::value::Table, out: &mut BTreeSet<String>) {
    for (key, val) in tbl {
        out.insert(key.clone());
        if let Some(pkg) = val
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(toml::Value::as_str)
        {
            out.insert(pkg.to_string());
        }
    }
}

fn dependency_names(manifest_path: &Path, include_dev: bool) -> BTreeSet<String> {
    let raw = std::fs::read_to_string(manifest_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", manifest_path.display()));
    let parsed: toml::Value = raw
        .parse()
        .unwrap_or_else(|e| panic!("invalid TOML in {}: {e}", manifest_path.display()));
    let mut names = BTreeSet::new();
    let sections: &[&str] = if include_dev {
        &["dependencies", "build-dependencies", "dev-dependencies"]
    } else {
        &["dependencies", "build-dependencies"]
    };
    for section in sections {
        if let Some(tbl) = parsed.get(*section).and_then(toml::Value::as_table) {
            collect_dep_table(tbl, &mut names);
        }
    }
    if let Some(targets) = parsed.get("target").and_then(toml::Value::as_table) {
        for target_cfg in targets.values() {
            for section in sections {
                if let Some(tbl) = target_cfg.get(*section).and_then(toml::Value::as_table) {
                    collect_dep_table(tbl, &mut names);
                }
            }
        }
    }
    names
}

fn workspace_manifest_map(root: &Path) -> BTreeMap<String, PathBuf> {
    let mut map = BTreeMap::new();
    for rel in [
        "crates/yezi-model/Cargo.toml",
        "crates/yezi-assets/Cargo.toml",
        "crates/yezi-scanner/Cargo.toml",
        "crates/yezi-net/Cargo.toml",
        "crates/yezi-db/Cargo.toml",
        "crates/yezi-desktop/Cargo.toml",
        "crates/yezi-recommend/Cargo.toml",
        "crates/yezi-catalog/Cargo.toml",
        "crates/yezi-core/Cargo.toml",
        "crates/yezi-gpui/Cargo.toml",
        "src-tauri/Cargo.toml",
        "xtask/Cargo.toml",
    ] {
        let full = root.join(rel);
        let raw = std::fs::read_to_string(&full).unwrap();
        let doc: toml::Value = raw.parse().unwrap();
        let name = doc["package"]["name"].as_str().unwrap().to_string();
        map.insert(name, full);
    }
    map
}

/// 沿工作区成员 `[dependencies]` / `[build-dependencies]` / `[target.*.dependencies]` 递归展开传递依赖闭包。
fn transitive_workspace_deps(root: &Path, start_pkg: &str) -> BTreeSet<String> {
    let manifests = workspace_manifest_map(root);
    let mut visited_pkgs = BTreeSet::new();
    let mut all_deps = BTreeSet::new();
    let mut stack = vec![start_pkg.to_string()];

    while let Some(pkg) = stack.pop() {
        if !visited_pkgs.insert(pkg.clone()) {
            continue;
        }
        let Some(manifest) = manifests.get(&pkg) else {
            continue;
        };
        for dep in dependency_names(manifest, false) {
            all_deps.insert(dep.clone());
            if manifests.contains_key(&dep) && !visited_pkgs.contains(&dep) {
                stack.push(dep);
            }
        }
    }
    all_deps
}

fn matches_rule(dep: &str, rule: &str) -> bool {
    if let Some(prefix) = rule.strip_suffix('*') {
        dep == prefix || dep.starts_with(prefix)
    } else {
        dep == rule
    }
}

fn assert_no_forbidden_deps(scope: &str, deps: &BTreeSet<String>, forbidden_rules: &[&str]) {
    for rule in forbidden_rules {
        if let Some(hit) = deps.iter().find(|d| matches_rule(d, rule)) {
            panic!("`{scope}` must not depend on `{hit}` (matched rule `{rule}`)");
        }
    }
}

fn visit_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            visit_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn core_crates_never_depend_on_ui_or_shell_crates() {
    let root = workspace_root();
    let forbidden = ["tauri*", "gpui*", "rfd"];
    for core_manifest in [
        "crates/yezi-model/Cargo.toml",
        "crates/yezi-assets/Cargo.toml",
        "crates/yezi-scanner/Cargo.toml",
        "crates/yezi-net/Cargo.toml",
        "crates/yezi-db/Cargo.toml",
        "crates/yezi-desktop/Cargo.toml",
        "crates/yezi-recommend/Cargo.toml",
        "crates/yezi-catalog/Cargo.toml",
        "crates/yezi-core/Cargo.toml",
    ] {
        let deps = dependency_names(&root.join(core_manifest), true);
        assert_no_forbidden_deps(core_manifest, &deps, &forbidden);
    }
}

#[test]
fn mobile_universal_foundation_crates_have_no_db_http_or_desktop_os_deps() {
    let root = workspace_root();
    let forbidden = [
        "rusqlite",
        "reqwest",
        "tokio",
        "windows-sys",
        "winreg",
        "xz2",
        "tar",
        "yezi-scanner",
        "yezi-desktop",
    ];
    for pkg in ["yezi-model", "yezi-assets"] {
        let deps = transitive_workspace_deps(&root, pkg);
        assert_no_forbidden_deps(pkg, &deps, &forbidden);
    }
}

#[test]
fn mobile_universal_layer_crates_never_depend_on_desktop_only_crates() {
    let root = workspace_root();

    let net_deps = transitive_workspace_deps(&root, "yezi-net");
    assert_no_forbidden_deps(
        "yezi-net",
        &net_deps,
        &[
            "rusqlite",
            "yezi-assets",
            "yezi-scanner",
            "yezi-desktop",
            "tar",
            "xz2",
        ],
    );

    let db_deps = transitive_workspace_deps(&root, "yezi-db");
    assert_no_forbidden_deps(
        "yezi-db",
        &db_deps,
        &[
            "reqwest",
            "tokio",
            "yezi-net",
            "yezi-scanner",
            "yezi-desktop",
            "windows-sys",
            "winreg",
            "tar",
            "xz2",
        ],
    );

    let rec_deps = transitive_workspace_deps(&root, "yezi-recommend");
    assert_no_forbidden_deps(
        "yezi-recommend",
        &rec_deps,
        &[
            "reqwest",
            "tokio",
            "yezi-net",
            "yezi-scanner",
            "yezi-desktop",
            "windows-sys",
            "winreg",
            "tar",
            "xz2",
        ],
    );

    let catalog_deps = transitive_workspace_deps(&root, "yezi-catalog");
    assert_no_forbidden_deps(
        "yezi-catalog",
        &catalog_deps,
        &["yezi-scanner", "yezi-desktop", "tar", "xz2"],
    );

    let core_direct_deps = dependency_names(&root.join("crates/yezi-core/Cargo.toml"), false);
    assert_no_forbidden_deps(
        "crates/yezi-core/Cargo.toml",
        &core_direct_deps,
        &["windows-sys", "winreg", "tar", "xz2"],
    );
}

#[test]
fn yezi_model_stays_zero_io_and_zero_env() {
    let root = workspace_root();
    let mut files = Vec::new();
    visit_rs_files(&root.join("crates/yezi-model/src"), &mut files);
    assert!(!files.is_empty(), "expected Rust sources in yezi-model");

    for path in files {
        let content = std::fs::read_to_string(&path).unwrap();
        for forbidden in [
            "std::env::",
            "std::fs::",
            ".is_dir()",
            ".is_file()",
            ".exists()",
        ] {
            assert!(
                !content.contains(forbidden),
                "Layer 0 crate yezi-model file {} must stay zero-IO/zero-env (found `{forbidden}`)",
                path.display()
            );
        }
    }
}

#[test]
fn desktop_scanner_crate_has_no_db_or_http_deps() {
    let root = workspace_root();
    let deps = transitive_workspace_deps(&root, "yezi-scanner");
    assert_no_forbidden_deps("yezi-scanner", &deps, &["rusqlite", "reqwest", "tokio"]);
}

#[test]
fn core_crates_never_branch_on_tauri_or_gpui_features() {
    let root = workspace_root();
    let core_crates = [
        "crates/yezi-model",
        "crates/yezi-assets",
        "crates/yezi-scanner",
        "crates/yezi-net",
        "crates/yezi-db",
        "crates/yezi-desktop",
        "crates/yezi-recommend",
        "crates/yezi-catalog",
        "crates/yezi-core",
    ];
    let mut files = Vec::new();
    for crate_dir in core_crates {
        let base = root.join(crate_dir);
        // 检查 [features] 表是否声明 tauri / gpui 分叉特性
        let manifest_raw = std::fs::read_to_string(base.join("Cargo.toml")).unwrap();
        let manifest_doc: toml::Value = manifest_raw.parse().unwrap();
        if let Some(features) = manifest_doc.get("features").and_then(toml::Value::as_table) {
            for feat in features.keys() {
                assert!(
                    feat != "tauri" && feat != "gpui",
                    "{crate_dir}/Cargo.toml must not define shell fork feature `{feat}`"
                );
            }
        }
        visit_rs_files(&base.join("src"), &mut files);
        visit_rs_files(&base.join("tests"), &mut files);
        let build_rs = base.join("build.rs");
        if build_rs.is_file() {
            files.push(build_rs);
        }
    }
    assert!(!files.is_empty(), "expected Rust sources in core crates");

    for path in files {
        // 跳过架构守卫自身（本文件包含被禁字符串常量用于断言）
        if path.ends_with("architecture_guards.rs") {
            continue;
        }
        let content = std::fs::read_to_string(&path).unwrap();
        for forbidden in [
            "feature = \"tauri\"",
            "feature = \"gpui\"",
            "feature=\"tauri\"",
            "feature=\"gpui\"",
        ] {
            assert!(
                !content.contains(forbidden),
                "core source {} must not contain conditional fork `{forbidden}`",
                path.display()
            );
        }
    }
}

#[test]
fn thin_shells_never_depend_directly_on_db_http_or_internal_backend_crates() {
    let root = workspace_root();
    let forbidden = [
        "rusqlite",
        "reqwest",
        "yezi-model",
        "yezi-assets",
        "yezi-scanner",
        "yezi-net",
        "yezi-db",
        "yezi-desktop",
        "yezi-recommend",
        "yezi-catalog",
    ];
    for shell_manifest in ["src-tauri/Cargo.toml", "crates/yezi-gpui/Cargo.toml"] {
        let deps = dependency_names(&root.join(shell_manifest), true);
        assert_no_forbidden_deps(shell_manifest, &deps, &forbidden);
    }
}

#[test]
fn tauri_shell_source_tree_stays_within_thin_bridge_allowlist() {
    let root = workspace_root();
    let tauri_src = root.join("src-tauri/src");
    let mut files = Vec::new();
    visit_rs_files(&tauri_src, &mut files);
    assert!(!files.is_empty(), "expected Rust sources in src-tauri/src");

    const ALLOWED: &[&str] = &[
        "commands.rs",
        "event_bridge.rs",
        "icon_codec.rs",
        "lib.rs",
        "main.rs",
        "window_size.rs",
        "z_log.rs",
    ];

    for file in files {
        let rel = file
            .strip_prefix(&tauri_src)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        assert!(
            ALLOWED.contains(&rel.as_str()),
            "src-tauri/src/{rel} is outside thin-shell allowlist {ALLOWED:?}; put shared backend logic in crates/yezi-* instead (ADR-0037)"
        );
    }
}

#[test]
fn wire_dto_json_contracts_stay_backward_compatible() {
    use yezi_core::events::{CoreEvent, UpdateCheckFinished, UpdateCheckProgress};
    use yezi_core::icons::{IconFetchCtx, IconReadyPayload};
    use yezi_core::models::{
        AppCore, AppDetail, AppSummary, DownloadProgressPayload, DownloadState, DownloadTask,
        HostQuotaEvent, InstallMode, InstallScope, UpdateItem, WatchUpdatedPayload,
    };

    let progress = DownloadProgressPayload {
        task_id: "acme/tool".to_string(),
        downloaded_bytes: 512,
        total_bytes: 1024,
        speed_bytes_per_sec: 256,
        state: DownloadState::Verified,
        message: Some("ok".to_string()),
        file_name: Some("tool.zip".to_string()),
    };
    let val = serde_json::to_value(&progress).unwrap();
    assert_eq!(val["task_id"], "acme/tool");
    assert_eq!(val["state"], "verified");
    assert_eq!(val["file_name"], "tool.zip");

    let task = DownloadTask::from_progress(progress.clone(), 1_700_000_000);
    let task_val = serde_json::to_value(&task).unwrap();
    assert!(task_val.get("progress").is_none());
    assert_eq!(task_val["task_id"], "acme/tool");
    assert_eq!(task_val["updated_at"], 1_700_000_000);

    assert_eq!(
        serde_json::to_string(&InstallMode::Update).unwrap(),
        "\"update\""
    );
    assert_eq!(
        serde_json::to_string(&InstallScope::YeziPortable).unwrap(),
        "\"yezi_portable\""
    );

    // 核心应用卡片与详情 DTO 字段名（snake_case + flatten）契约守卫
    let core = AppCore {
        id: "acme/tool".to_string(),
        name: "Tool".to_string(),
        description_en: None,
        owner: "acme".to_string(),
        repo: "tool".to_string(),
        icon: String::new(),
        icon_bg: "#18181b".to_string(),
        description: "desc".to_string(),
        stars: 42,
        forks: 3,
        license: "MIT".to_string(),
        latest_version: "v1.0.0".to_string(),
        category: "dev".to_string(),
        category_name: "Developer".to_string(),
        is_verified: true,
        forge: Some("github".to_string()),
        forge_host: Some("github.com".to_string()),
        homepage: None,
        platforms: vec!["windows".to_string()],
        is_cataloged: Some(true),
        source: None,
        status: None,
        added_at: None,
        alternatives: vec![],
    };
    let summary_val = serde_json::to_value(AppSummary { core: core.clone() }).unwrap();
    assert_eq!(summary_val["id"], "acme/tool");
    assert_eq!(summary_val["latest_version"], "v1.0.0");
    assert_eq!(summary_val["is_cataloged"], true);

    let detail_val = serde_json::to_value(AppDetail {
        core,
        changelog: String::new(),
        readme_markdown: "# Tool".to_string(),
        readme_variants: None,
        releases: vec![],
        cached_at: Some(1),
        is_stale: None,
        is_private: false,
    })
    .unwrap();
    assert_eq!(detail_val["id"], "acme/tool");
    assert_eq!(detail_val["readme_markdown"], "# Tool");
    assert!(detail_val["releases"].is_array());

    // 10 类 CoreEvent 载荷字段契约守卫
    let quota = HostQuotaEvent {
        host: "github.com".to_string(),
        rate_limit_remaining: Some(4999),
        rate_limit_limit: Some(5000),
        rate_limit_reset: Some(1_700_000_000),
    };
    assert_eq!(
        serde_json::to_value(&quota).unwrap()["rate_limit_reset"],
        1_700_000_000
    );

    let watch = WatchUpdatedPayload {
        app_id: "acme/tool".to_string(),
        version: "v1.1.0".to_string(),
    };
    assert_eq!(serde_json::to_value(&watch).unwrap()["version"], "v1.1.0");

    let icon_ready = IconReadyPayload {
        id: "acme/tool".to_string(),
        path: PathBuf::from("icon.png"),
        url: "https://cdn.simpleicons.org/tool".to_string(),
        level: 2,
        via: "live".to_string(),
        context: IconFetchCtx::Search {
            search_id: "s1".to_string(),
            gen: 1,
        },
    };
    let icon_val = serde_json::to_value(&icon_ready).unwrap();
    assert_eq!(icon_val["level"], 2);
    assert_eq!(icon_val["url"], "https://cdn.simpleicons.org/tool");
    assert_eq!(icon_val["context"]["kind"], "search");

    let check_prog = UpdateCheckProgress {
        checked: 1,
        total: 5,
        app_id: "acme/tool".to_string(),
        app_name: "Tool".to_string(),
    };
    assert_eq!(serde_json::to_value(&check_prog).unwrap()["total"], 5);

    let update_item = UpdateItem {
        app_id: "acme/tool".to_string(),
        app_name: "Tool".to_string(),
        current_version: "v1.0.0".to_string(),
        latest_version: "v1.1.0".to_string(),
        changelog: String::new(),
        icon: None,
        icon_bg: None,
    };
    assert_eq!(
        serde_json::to_value(&update_item).unwrap()["latest_version"],
        "v1.1.0"
    );

    let check_done = UpdateCheckFinished {
        total_checked: 5,
        total_found: 1,
    };
    assert_eq!(serde_json::to_value(&check_done).unwrap()["total_found"], 1);

    // 穷举匹配所有 CoreEvent 变体：新增或删减变体将触发编译期失败，确保双壳桥接同步更新。
    let all_events = [
        CoreEvent::QuotaUpdated(quota),
        CoreEvent::WatchUpdated(watch),
        CoreEvent::OAuthExpired,
        CoreEvent::AffinityUpdated,
        CoreEvent::CatalogSynced,
        CoreEvent::IconReady(icon_ready),
        CoreEvent::DownloadProgress(progress),
        CoreEvent::UpdateCheckProgress(check_prog),
        CoreEvent::UpdateItemFound(update_item),
        CoreEvent::UpdateCheckFinished(check_done),
    ];
    let mut distinct_tags = BTreeSet::new();
    for ev in &all_events {
        let tag = match ev {
            CoreEvent::QuotaUpdated(_) => "quota",
            CoreEvent::WatchUpdated(_) => "watch",
            CoreEvent::OAuthExpired => "oauth_expired",
            CoreEvent::AffinityUpdated => "affinity",
            CoreEvent::CatalogSynced => "catalog_synced",
            CoreEvent::IconReady(_) => "icon_ready",
            CoreEvent::DownloadProgress(_) => "download_progress",
            CoreEvent::UpdateCheckProgress(_) => "update_check_progress",
            CoreEvent::UpdateItemFound(_) => "update_item_found",
            CoreEvent::UpdateCheckFinished(_) => "update_check_finished",
        };
        distinct_tags.insert(tag);
    }
    assert_eq!(distinct_tags.len(), 10);
}

#[test]
fn static_assets_stay_single_source() {
    let root = workspace_root();

    assert!(
        root.join("src/data/builtin-alternatives.json").is_file(),
        "canonical src/data/builtin-alternatives.json must exist"
    );
    assert!(
        !root
            .join("crates/yezi-model/src/builtin-alternatives.json")
            .exists(),
        "duplicate crates/yezi-model/src/builtin-alternatives.json must not exist"
    );

    assert!(root.join("app-icon.svg").is_file());
    assert!(root.join("app-icon-small.svg").is_file());
    assert!(root.join("src-tauri/icons/icon.ico").is_file());
    assert!(root.join("src-tauri/icons/icon.icns").is_file());
    assert!(
        !root.join("packaging/icons").exists(),
        "duplicate packaging/icons/ must not exist; share src-tauri/icons/ and root SVGs"
    );
}
