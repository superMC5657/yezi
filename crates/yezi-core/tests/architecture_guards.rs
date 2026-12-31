#![cfg(yezi_desktop)]

//! 架构边界与契约守卫测试（ADR-0037）：
//! 1. 所有后端分层 Crate 严禁依赖 UI/壳层 crate（含 `package = ...` 改名与 `tauri*`/`gpui*` 前缀），
//!    且 `src/`、`tests/`、`build.rs` 与 `[features]` 严禁出现 `tauri` / `gpui` 条件编译分叉；
//! 2. 全平台通用 Crate 按各自规则校验工作区传递依赖闭包（规则见 ADR-0037 / Spec §2）：
//!    - `yezi-model` / `yezi-assets`：零 DB / HTTP / Tokio / 桌面 OS 依赖，且不向上依赖 `yezi-net` 及更高层；
//!    - `yezi-net`：零 `rusqlite` / `yezi-assets` / `yezi-scanner` / `yezi-desktop` / 归档依赖
//!      （`windows-sys` / `winreg` 仅经 `cfg(windows)` 条件依赖引入）；
//!    - `yezi-db` / `yezi-recommend`：零网络、Tokio、`yezi-net` 与桌面依赖；
//!    - `yezi-catalog`：允许网络与 Tokio，零 `yezi-scanner` / `yezi-desktop` / 归档依赖，且自身不直接声明桌面 OS 依赖；
//!    - `yezi-model` 源码零运行时 IO / 环境变量访问，编译期嵌入资源不得越出 crate 目录；
//! 3. 桌面和移动薄壳严禁在 `Cargo.toml` 中直接声明 `rusqlite`/`reqwest`
//!    或绕过 `yezi-core` 直连下层内部 Crate，且 `apps/tauri/src-tauri/src/` 文件树受白名单锁死；
//! 4. 跨端核心 DTO 与 `CoreEvent` 线缆契约保持向后兼容（含穷举变体校验）。

#[path = "architecture_guards/shell_boundaries.rs"]
mod shell_boundaries;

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
        "crates/yezi-plugins/Cargo.toml",
        "crates/yezi-recommend/Cargo.toml",
        "crates/yezi-catalog/Cargo.toml",
        "crates/yezi-core/Cargo.toml",
        "apps/gpui/Cargo.toml",
        "apps/tauri/src-tauri/Cargo.toml",
        "apps/mobile/src-tauri/Cargo.toml",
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

// Let Cargo evaluate target predicates, aliases, feature unification and transitive
// build dependencies. Manifest traversal alone includes inactive desktop targets.
fn android_target_tree(root: &Path, isolated: bool) -> BTreeSet<String> {
    let mut cargo = std::process::Command::new(env!("CARGO"));
    cargo.current_dir(root).args([
        "tree",
        "--locked",
        "-p",
        "yezi-core",
        "--target",
        "aarch64-linux-android",
        "--prefix",
        "none",
        "--format",
        "{p}",
        "--color",
        "never",
    ]);
    if isolated {
        cargo.args([
            "-e",
            "normal,build,dev",
            "--features",
            "test-isolated-config",
        ]);
    } else {
        cargo.args(["-e", "normal,build"]);
    }
    let output = cargo.output().expect("run cargo tree");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let packages: BTreeSet<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(String::from))
        .collect();
    assert!(packages.contains("yezi-core"));
    packages
}

const UI_DEPENDENCIES: &[&str] = &["tauri*", "gpui*", "rfd"];

fn android_target_violation(packages: &BTreeSet<String>) -> Option<&String> {
    packages.iter().find(|name| {
        [
            "yezi-desktop",
            "yezi-scanner",
            "yezi-plugins",
            "yezi-tauri",
            "yezi-gpui",
        ]
        .iter()
        .chain(UI_DEPENDENCIES)
        .any(|rule| matches_rule(name, rule))
    })
}

#[test]
fn android_target_excludes_desktop_and_ui_including_isolated_tests() {
    for isolated in [false, true] {
        let packages = android_target_tree(&workspace_root(), isolated);
        assert!(packages.contains("yezi-catalog"));
        assert_eq!(
            android_target_violation(&packages),
            None,
            "isolated={isolated}"
        );
    }
}

#[test]
fn android_target_guard_catches_renamed_indirect_build_dependency() {
    for package in ["yezi-plugins", "rfd"] {
        check_indirect_build_dependency(package);
    }
}

fn check_indirect_build_dependency(package: &str) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let core = r#"
        [workspace]
        [features]
        test-isolated-config = []
        [target.'cfg(target_os = "android")'.dev-dependencies]
        helper = { path = "helper" }
    "#;
    let helper = format!(
        r#"
        [build-dependencies]
        alias = {{ package = "{package}", path = "../{package}" }}
    "#
    );
    for (name, edges) in [
        ("yezi-core", core),
        ("helper", helper.as_str()),
        (package, ""),
    ] {
        let dir = if name == "yezi-core" {
            root.to_owned()
        } else {
            root.join(name)
        };
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/lib.rs"), "").unwrap();
        let package = format!(
            "[package]
name='{name}'
version='0.0.0'
edition='2021'"
        );
        std::fs::write(
            dir.join("Cargo.toml"),
            format!(
                "{package}
{edges}
"
            ),
        )
        .unwrap();
    }
    std::fs::write(root.join("helper/build.rs"), "fn main() {}").unwrap();
    assert!(std::process::Command::new(env!("CARGO"))
        .current_dir(root)
        .args(["generate-lockfile", "--offline"])
        .status()
        .unwrap()
        .success());
    assert_eq!(
        android_target_violation(&android_target_tree(root, false)),
        None
    );
    assert_eq!(
        android_target_violation(&android_target_tree(root, true)).map(String::as_str),
        Some(package)
    );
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
    for core_manifest in [
        "crates/yezi-model/Cargo.toml",
        "crates/yezi-assets/Cargo.toml",
        "crates/yezi-scanner/Cargo.toml",
        "crates/yezi-net/Cargo.toml",
        "crates/yezi-db/Cargo.toml",
        "crates/yezi-desktop/Cargo.toml",
        "crates/yezi-plugins/Cargo.toml",
        "crates/yezi-recommend/Cargo.toml",
        "crates/yezi-catalog/Cargo.toml",
        "crates/yezi-core/Cargo.toml",
    ] {
        let deps = dependency_names(&root.join(core_manifest), true);
        assert_no_forbidden_deps(core_manifest, &deps, UI_DEPENDENCIES);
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
        "yezi-plugins",
    ];
    let higher_layers = [
        "yezi-net",
        "yezi-db",
        "yezi-recommend",
        "yezi-catalog",
        "yezi-core",
    ];
    for pkg in ["yezi-model", "yezi-assets"] {
        let deps = transitive_workspace_deps(&root, pkg);
        assert_no_forbidden_deps(pkg, &deps, &forbidden);
        assert_no_forbidden_deps(pkg, &deps, &higher_layers);
    }
    let model_deps = transitive_workspace_deps(&root, "yezi-model");
    assert_no_forbidden_deps("yezi-model", &model_deps, &["yezi-assets"]);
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
            "yezi-plugins",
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
            "yezi-plugins",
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
            "yezi-plugins",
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
        &["yezi-scanner", "yezi-desktop", "yezi-plugins", "tar", "xz2"],
    );
    // `windows-sys` / `winreg` 经 `yezi-net` 的 `cfg(windows)` 条件依赖进入闭包；catalog 自身不得直接声明。
    let catalog_direct_deps = dependency_names(&root.join("crates/yezi-catalog/Cargo.toml"), false);
    assert_no_forbidden_deps(
        "crates/yezi-catalog/Cargo.toml",
        &catalog_direct_deps,
        &["windows-sys", "winreg"],
    );

    let core_direct_deps = dependency_names(&root.join("crates/yezi-core/Cargo.toml"), false);
    assert_no_forbidden_deps(
        "crates/yezi-core/Cargo.toml",
        &core_direct_deps,
        &["windows-sys", "winreg", "tar", "xz2"],
    );
}

/// 运行时 IO / 环境访问模块：任何 `std::<mod>` 路径或 `std::{..}` 分组导入中出现即视为违规。
const ZERO_IO_FORBIDDEN_STD_MODULES: &[&str] = &["fs", "env", "net", "process"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// 返回源码中引用的被禁 `std` 子模块（覆盖 `std::fs::read`、`use std::fs;`、`use std::{env, fs};`）。
fn forbidden_std_modules(content: &str) -> BTreeSet<&'static str> {
    let mut hits = BTreeSet::new();
    let mut rest = content;
    while let Some(idx) = rest.find("std::") {
        let preceded_by_ident = rest[..idx].chars().next_back().is_some_and(is_ident_char);
        let after = &rest[idx + "std::".len()..];
        rest = after;
        if preceded_by_ident {
            continue;
        }
        let segment = if let Some(group) = after.strip_prefix('{') {
            let mut depth = 1usize;
            let end = group
                .char_indices()
                .find(|&(_, c)| {
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map_or(group.len(), |(i, _)| i);
            // 仅取分组内各条目的首段（`sync::{Arc}` 取 `sync`）。
            group[..end]
                .split(',')
                .filter_map(|item| item.trim().split(|c: char| !is_ident_char(c)).next())
                .collect::<Vec<_>>()
        } else {
            vec![after
                .split(|c: char| !is_ident_char(c))
                .next()
                .unwrap_or_default()]
        };
        for name in segment {
            if let Some(hit) = ZERO_IO_FORBIDDEN_STD_MODULES.iter().find(|m| **m == name) {
                hits.insert(*hit);
            }
        }
    }
    hits
}

/// 提取 `include_str!` / `include_bytes!` 的字面量路径参数。
fn include_macro_paths(content: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for mac in ["include_str!(", "include_bytes!("] {
        let mut rest = content;
        while let Some(idx) = rest.find(mac) {
            rest = rest[idx + mac.len()..].trim_start();
            if let Some((path, _)) = rest.strip_prefix('"').and_then(|s| s.split_once('"')) {
                paths.push(path.to_owned());
            }
        }
    }
    paths
}

/// 词法归一化（不访问文件系统）：消解 `.` 与 `..` 段。
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[test]
fn zero_io_guard_detects_grouped_and_aliased_std_imports() {
    let hits = |src: &str| forbidden_std_modules(src).into_iter().collect::<Vec<_>>();
    assert_eq!(hits("let _ = std::fs::read(p);"), vec!["fs"]);
    assert_eq!(hits("use std::fs;\nfs::read(p);"), vec!["fs"]);
    assert_eq!(hits("use std::{env, fs as f};"), vec!["env", "fs"]);
    assert_eq!(
        hits("use std::{collections::{HashMap}, process::Command};"),
        vec!["process"]
    );
    assert!(hits("use std::collections::{HashMap, HashSet};\nuse std::sync::OnceLock;").is_empty());
    assert!(hits("use std::fmt;\nlet x = mystd::fs::thing;").is_empty());
}

#[test]
fn yezi_model_stays_zero_io_and_zero_env() {
    let root = workspace_root();
    let crate_dir = root.join("crates/yezi-model");
    let mut files = Vec::new();
    visit_rs_files(&crate_dir.join("src"), &mut files);
    assert!(!files.is_empty(), "expected Rust sources in yezi-model");

    for path in files {
        let content = std::fs::read_to_string(&path).unwrap();
        let hits = forbidden_std_modules(&content);
        assert!(
            hits.is_empty(),
            "Layer 0 crate yezi-model file {} must stay zero-IO/zero-env (references std::{hits:?})",
            path.display()
        );
        for forbidden in [
            ".is_dir()",
            ".is_file()",
            ".exists()",
            "env!(",
            "option_env!(",
        ] {
            assert!(
                !content.contains(forbidden),
                "Layer 0 crate yezi-model file {} must stay zero-IO/zero-env (found `{forbidden}`)",
                path.display()
            );
        }
        let file_dir = path.parent().unwrap();
        for rel in include_macro_paths(&content) {
            let resolved = normalize_lexically(&file_dir.join(&rel));
            assert!(
                resolved.starts_with(normalize_lexically(&crate_dir)),
                "yezi-model file {} embeds `{rel}` from outside the crate; keep embedded data under crates/yezi-model so the crate packages standalone",
                path.display()
            );
        }
    }
}

#[test]
fn plugin_service_stays_outside_application_and_shell_layers() {
    let root = workspace_root();
    let direct = dependency_names(&root.join("crates/yezi-plugins/Cargo.toml"), true);
    assert_no_forbidden_deps(
        "yezi-plugins",
        &direct,
        &[
            "reqwest",
            "rusqlite",
            "yezi-db",
            "yezi-core",
            "yezi-desktop",
        ],
    );
    let deps = transitive_workspace_deps(&root, "yezi-plugins");
    assert!(deps
        .iter()
        .filter(|d| d.starts_with("yezi-"))
        .all(|d| matches!(d.as_str(), "yezi-net" | "yezi-model")));
    assert_no_forbidden_deps("yezi-plugins", &deps, &["rusqlite", "tauri*", "gpui*"]);
}

#[test]
fn desktop_scanner_crate_has_no_db_or_http_deps() {
    let root = workspace_root();
    let deps = transitive_workspace_deps(&root, "yezi-scanner");
    assert_no_forbidden_deps(
        "yezi-scanner",
        &deps,
        &["rusqlite", "reqwest", "tokio", "yezi-plugins"],
    );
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
        "crates/yezi-plugins",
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
        "yezi-plugins",
        "yezi-recommend",
        "yezi-catalog",
    ];
    for shell_manifest in [
        "apps/tauri/src-tauri/Cargo.toml",
        "apps/gpui/Cargo.toml",
        "apps/mobile/src-tauri/Cargo.toml",
    ] {
        let deps = dependency_names(&root.join(shell_manifest), true);
        assert_no_forbidden_deps(shell_manifest, &deps, &forbidden);
    }
}

#[test]
fn tauri_shell_source_tree_stays_within_thin_bridge_allowlist() {
    let root = workspace_root();
    let tauri_src = root.join("apps/tauri/src-tauri/src");
    let mut files = Vec::new();
    visit_rs_files(&tauri_src, &mut files);
    assert!(
        !files.is_empty(),
        "expected Rust sources in apps/tauri/src-tauri/src"
    );

    const ALLOWED: &[&str] = &[
        "commands.rs",
        "event_bridge.rs",
        "icon_codec.rs",
        "lib.rs",
        "main.rs",
        "window_material.rs",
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
            "apps/tauri/src-tauri/src/{rel} is outside thin-shell allowlist {ALLOWED:?}; put shared backend logic in crates/yezi-* instead (ADR-0037)"
        );
    }
}

#[test]
fn event_transport_stays_within_the_inline_payload_budget() {
    use std::mem::size_of;
    use yezi_core::event_stream::{BridgedEvent, StreamEvent};
    use yezi_core::events::{CoreEvent, EventHub};

    // A release can grow independently of every object carrying it.
    // UpdateItem owns seven strings (including optional icons) and one target handle.
    let word = size_of::<usize>();
    assert!(size_of::<Option<yezi_core::models::SharedReleaseTarget>>() <= word);
    assert!(size_of::<yezi_core::models::UpdateItem>() <= 7 * size_of::<String>() + word);
    // The row stores the item handle, two timestamps and decision flags.
    assert!(size_of::<yezi_core::db::UpdateCheckRow>() <= word + 4 * size_of::<u64>());

    // ADR-0041: IconReady has five owned strings/paths including the lane key.
    // Leave room for generation, level, discriminants and target-specific padding.
    // Do not derive the limit from a growing DTO or the event enum itself.
    let inline = 5 * size_of::<String>() + 5 * size_of::<u64>();
    let slot = size_of::<CoreEvent>();
    assert!(
        slot <= inline,
        "CoreEvent {slot} > {inline} bytes ({} bytes of inline ring payload). Review ownership in ADR-0041.",
        slot * EventHub::DEFAULT_CAPACITY
    );
    // A delivery adds coverage. Recovery carries collection handles and generation metadata.
    assert!(size_of::<StreamEvent>() <= inline + size_of::<u64>());
    assert!(size_of::<BridgedEvent>() <= inline + 4 * size_of::<u64>());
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
        attempt_id: None,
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
        released_at: None,
        alternatives: vec![],
    };
    let summary_val = serde_json::to_value(AppSummary { core: core.clone() }).unwrap();
    assert_eq!(summary_val["id"], "acme/tool");
    assert_eq!(summary_val["latest_version"], "v1.0.0");
    assert_eq!(summary_val["is_cataloged"], true);

    let detail_val = serde_json::to_value(AppDetail {
        release_target: None,
        release: None,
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

    // CoreEvent 载荷字段契约守卫
    let quota = HostQuotaEvent {
        resource: Default::default(),
        host: "github.com".to_string(),
        rate_limit_remaining: Some(4999),
        rate_limit_limit: Some(5000),
        revision: 0,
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
        release_target: None,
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
        CoreEvent::PluginsChanged(42),
        CoreEvent::QuotaUpdated(quota),
        CoreEvent::WatchUpdated(watch),
        CoreEvent::OAuthExpired,
        CoreEvent::AffinityUpdated,
        CoreEvent::CatalogSynced,
        CoreEvent::IconReady(icon_ready),
        CoreEvent::DownloadProgress(progress),
        CoreEvent::UpdateCheckProgress(check_prog),
        CoreEvent::UpdateItemFound(std::sync::Arc::new(update_item)),
        CoreEvent::UpdateCheckFinished(check_done),
    ];
    let mut distinct_tags = BTreeSet::new();
    for ev in &all_events {
        let tag = match ev {
            CoreEvent::PluginsChanged(_) => "plugins_changed",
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
    assert_eq!(distinct_tags.len(), 11);
}

const SHARED_RESOURCES: &[&str] = &[
    "assets/brand/app-icon.svg",
    "assets/brand/app-icon-small.svg",
    "assets/brand/preview/app-icon.svg",
    "assets/brand/preview/app-icon-small.svg",
    "assets/data/catalog.json",
    "assets/locales/en-US.json",
    "assets/locales/zh-CN.json",
    "config/yezi.toml",
    "crates/yezi-model/data/builtin-alternatives.json",
    "crates/yezi-model/data/description-placeholders.txt",
];

fn scan_resource_dir(relative: &Path, name: &str) -> bool {
    const SKIP: &[&str] = &[
        ".git",
        ".scratch",
        ".idea",
        ".vscode",
        "tests",
        "fixtures",
        "__fixtures__",
        "__tests__",
        "target",
        "node_modules",
        "dist",
        "dist-demo",
        "dist-ssr",
        "coverage",
        "test-results",
    ];
    relative != Path::new("publish/yezi-catalog") && !SKIP.contains(&name)
}

fn is_product_config(path: &Path) -> bool {
    let Ok(doc) = std::fs::read_to_string(path)
        .unwrap()
        .parse::<toml::Table>()
    else {
        return false;
    };
    let field = |section: &str, key: &str| doc.get(section)?.get(key);
    if [
        ("catalog", "local_path"),
        ("catalog", "default_source_url"),
        ("compile_locks", "locked"),
    ]
    .iter()
    .any(|(section, key)| field(section, key).is_some())
    {
        return true;
    }

    // 兼容包含两个打包地址的旧配置。省略应用标识时，仅凭两个字段名无法区分普通工具。
    let text = |section, key| {
        field(section, key)?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let (Some(site), Some(mirror)) = (
        text("site", "web_base_url"),
        text("network", "default_mirror_url"),
    ) else {
        return false;
    };
    let bundled = yezi_core::config::ProjectConfig::default();
    match text("app", "identifier") {
        Some(id) => id == bundled.app.identifier,
        None => {
            site.trim_end_matches('/') == bundled.site.web_base_url.trim_end_matches('/')
                && mirror.trim_end_matches('/')
                    == yezi_core::mirror::DEFAULT_GH_PROXY.trim_end_matches('/')
        }
    }
}

fn misplaced_resources(root: &Path) -> BTreeSet<PathBuf> {
    const IMAGES: &[&str] = &[
        "svg", "svgz", "png", "apng", "ico", "icns", "jpg", "jpeg", "gif", "webp", "avif", "bmp",
        "tif", "tiff", "heic", "heif", "jxl", "jfif", "jpe", "jif", "jfi", "jp2", "jpx", "pjpeg",
        "pjp", "jng", "cur", "dib", "tga", "ppm", "pgm", "pbm", "pnm", "qoi",
    ];
    let workspace = workspace_root();
    let shared: Vec<_> = SHARED_RESOURCES
        .iter()
        .map(|source| std::fs::read(workspace.join(source)).unwrap())
        .collect();
    let mut violations = BTreeSet::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                if scan_resource_dir(relative, &name) {
                    dirs.push(path);
                }
                continue;
            }
            if SHARED_RESOURCES
                .iter()
                .any(|source| relative == Path::new(source))
            {
                continue;
            }
            let root_image = dir == root
                && name
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| IMAGES.contains(&ext));
            let reserved = if matches!(name.as_str(), "config.toml" | "yezi.toml") {
                dir == root || (kind.is_file() && is_product_config(&path))
            } else {
                SHARED_RESOURCES.iter().any(|source| {
                    Path::new(source).file_name().is_some_and(|basename| {
                        basename.to_string_lossy().eq_ignore_ascii_case(&name)
                    })
                })
            };
            // 仅对长度相同的候选文件读取内容，改名或更换扩展名也能识别副本。
            let copy = kind.is_file() && {
                let len = entry.metadata().unwrap().len();
                shared.iter().any(|bytes| {
                    bytes.len() as u64 == len && std::fs::read(&path).unwrap() == *bytes
                })
            };
            if root_image || reserved || copy {
                violations.insert(relative.to_owned());
            }
        }
    }
    violations
}

#[test]
fn catalog_seed_has_a_single_rust_embedding_site() {
    let root = workspace_root();
    let mut files = Vec::new();
    for dir in [
        "crates",
        "apps/gpui/src",
        "apps/tauri/src-tauri/src",
        "apps/mobile/src-tauri/src",
    ] {
        visit_rs_files(&root.join(dir), &mut files);
    }
    let seed = root.join("assets/data/catalog.json");
    let mut sites = Vec::new();
    for path in files {
        let content = std::fs::read_to_string(&path).unwrap();
        if !content.contains("catalog.json") {
            continue;
        }
        for rel in include_macro_paths(&content) {
            if normalize_lexically(&path.parent().unwrap().join(rel)) == seed {
                sites.push(path.strip_prefix(&root).unwrap().to_owned());
            }
        }
    }
    assert_eq!(
        sites,
        [PathBuf::from("crates/yezi-db/src/catalog.rs")],
        "use the shared embedded_catalog_json accessor instead of embedding another catalog"
    );
}

#[test]
fn resource_guard_distinguishes_product_files_from_tools_and_fixtures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let misplaced = [
        "catalog.json",
        "config.toml",
        "yezi.toml",
        "config/config.toml",
        "builtin-alternatives.json",
        "screenshot.JPG",
        "photo.JfIf",
        "photo.jpe",
        "photo.jxl",
        "photo.jpeg",
        "logo.webp",
        "preview.gif",
        "banner.avif",
        "apps/tauri/public/app-icon.svg",
        "apps/gpui/assets/app-icon-small.svg",
        "crates/yezi-net/src/config.toml",
        "apps/tauri/src/data/catalog.json",
        "scripts/catalog.json",
        "scripts/app-icon.svg",
        "new-client/public/app-icon-small.svg",
        "scripts/config.toml",
        "apps/gpui/assets/yezi.toml",
    ];
    let allowed = [
        "package.json",
        "tsconfig.json",
        "renovate.json",
        "tests/fixtures/config.toml",
        "tests/fixtures/yezi.toml",
        "crates/yezi-net/tests/fixtures/catalog.json",
        "apps/tauri/src/__fixtures__/config.toml",
        "publish/yezi-catalog/catalog.json",
        "apps/tauri/dist-demo/catalog.json",
        "apps/tauri/node_modules/pkg/config.toml",
        "apps/tauri/tools/config.toml",
        "apps/tauri/tools/yezi.toml",
        "crates/yezi-net/target-debug/config.toml",
        ".cargo/config.toml",
        ".scratch/example/catalog.json",
    ];
    for file in misplaced.iter().chain(&allowed) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = if allowed.contains(file) {
            "[tool]\nformat = true\n[app]\nidentifier = 'example.tool'"
        } else {
            "[catalog]\nlocal_path = 'catalog.json'"
        };
        std::fs::write(path, content).unwrap();
    }
    assert_eq!(
        misplaced_resources(root),
        misplaced.into_iter().map(PathBuf::from).collect()
    );
}

fn scan_config_fixtures(files: &[(&str, &str)]) -> BTreeSet<PathBuf> {
    let dir = tempfile::tempdir().unwrap();
    for (file, content) in files {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    misplaced_resources(dir.path())
}

#[test]
fn resource_guard_checks_config_contents_outside_the_workspace_root() {
    let tool = "[tool]\nformat = true";
    let violations = scan_config_fixtures(&[
        ("config/yezi.toml", "[compile_locks]\nlocked = ['app']"),
        ("scripts/YeZi.TOML", "[compile_locks]\nlocked = ['app']"),
        (
            "scripts/config.toml",
            "[catalog]\ndefault_source_url = 'https://example.org'",
        ),
        ("tools/YEZI.toml", tool),
        ("yezi.toml", tool),
        ("config.toml", tool),
    ]);
    assert_eq!(
        violations,
        [
            "scripts/YeZi.TOML",
            "scripts/config.toml",
            "yezi.toml",
            "config.toml"
        ]
        .map(PathBuf::from)
        .into()
    );
}

#[test]
fn resource_guard_distinguishes_yezi_packaging_identity_from_tool_settings() {
    let bundled = yezi_core::config::ProjectConfig::default();
    let urls = format!(
        "[site]\nweb_base_url = '{}/'\n[network]\ndefault_mirror_url = '{}'",
        bundled.site.web_base_url,
        yezi_core::mirror::DEFAULT_GH_PROXY
    );
    let preview = format!("[app]\nidentifier = 'com.yezi.app'\nchannel = 'preview'\n{urls}");
    let other_urls = "[site]\nweb_base_url = 'https://example.org'\n\
                      [network]\ndefault_mirror_url = 'https://mirror.example.org'";
    let stable = format!("[app]\nidentifier = ' com.yezi.app '\n{other_urls}");
    let other_app = format!("[app]\nidentifier = 'example.tool'\nchannel = 'preview'\n{urls}");
    let violations = scan_config_fixtures(&[
        ("apps/gpui/assets/yezi.toml", &preview),
        ("scripts/config.toml", &stable),
        ("tools/YeZi.TOML", &urls),
        ("tools/other/yezi.toml", &other_app),
        (
            "tools/metadata/yezi.toml",
            "[app]\nidentifier = 'com.yezi.app'",
        ),
        (
            "tools/site/yezi.toml",
            "[app]\nidentifier = 'com.yezi.app'\n[site]\nweb_base_url = 'https://example.org'",
        ),
        ("tools/network/config.toml", other_urls),
    ]);
    assert_eq!(
        violations,
        [
            "apps/gpui/assets/yezi.toml",
            "scripts/config.toml",
            "tools/YeZi.TOML"
        ]
        .map(PathBuf::from)
        .into()
    );
}

#[test]
fn resource_guard_detects_renamed_copies_and_root_product_json() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let copies = [
        ("assets/data/catalog.json", "catalog-copy.json"),
        ("assets/brand/app-icon.svg", "scripts/logo.svg"),
        ("assets/brand/app-icon.svg", "scripts/logo.bin"),
        ("assets/brand/app-icon-small.svg", "new-client/favicon.svg"),
        ("config/yezi.toml", "scripts/defaults.toml"),
        ("config/yezi.toml", "scripts/defaults.bin"),
        (
            "crates/yezi-model/data/builtin-alternatives.json",
            "apps/tauri/public/alternatives.json",
        ),
        ("assets/locales/zh-CN.json", "zh-CN.json"),
        ("assets/locales/en-US.json", "strings.json"),
        ("assets/locales/en-US.json", "scripts/renamed-locale.bin"),
    ];
    for (source, copy) in copies {
        let path = root.join(copy);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(workspace_root().join(source), path).unwrap();
    }
    let mut distinct = std::fs::read(root.join("scripts/logo.svg")).unwrap();
    distinct[0] ^= 1;
    std::fs::write(root.join("scripts/different.svg"), distinct).unwrap();
    std::fs::create_dir(root.join("fixtures")).unwrap();
    std::fs::copy(
        root.join("catalog-copy.json"),
        root.join("fixtures/sample.json"),
    )
    .unwrap();
    assert_eq!(
        misplaced_resources(root),
        copies
            .into_iter()
            .map(|(_, copy)| PathBuf::from(copy))
            .collect()
    );
}

#[test]
fn static_assets_stay_single_source() {
    let root = workspace_root();
    for path in SHARED_RESOURCES {
        assert!(root.join(path).is_file(), "missing {path}");
    }
    let violations = misplaced_resources(&root);
    assert!(violations.is_empty(), "misplaced resources: {violations:?}");
    for old_dir in ["apps/tauri/src/locales", "apps/gpui/locales"] {
        assert!(
            !root.join(old_dir).exists(),
            "stale shell locale directory {old_dir}"
        );
    }
    let locales: BTreeSet<_> = std::fs::read_dir(root.join("assets/locales"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        locales,
        ["en-US.json", "zh-CN.json"]
            .map(std::ffi::OsString::from)
            .into()
    );
    let icons = root.join("assets/brand/icons");
    let tauri = root.join("apps/tauri/src-tauri");
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(tauri.join("tauri.conf.json")).unwrap()).unwrap();
    let paths = config["bundle"]["icon"].as_array().unwrap();
    assert!(!paths.is_empty());
    for path in paths {
        let icon = tauri.join(path.as_str().unwrap()).canonicalize().unwrap();
        assert!(icon.starts_with(icons.canonicalize().unwrap()));
    }
    assert!(!tauri.join("icons").exists());
    assert!(icons.join("icon.ico").is_file());
    assert!(root.join("assets/brand/icons/icon.icns").is_file());
    assert!(
        !root.join("packaging/icons").exists(),
        "duplicate packaging/icons/ must not exist; share assets/brand/"
    );
}
