//! 架构边界与契约守卫测试（ADR-0037）：
//! 1. 所有后端分层 Crate 严禁依赖 UI/壳层 crate，严禁出现 `feature = "tauri"` / `feature = "gpui"` 条件编译分叉；
//! 2. 移动端通用底座（`yezi-model`、`yezi-assets`、`yezi-net`、`yezi-db`、`yezi-recommend`、`yezi-catalog`）严禁反向依赖桌面专属 crate（`yezi-scanner`、`yezi-desktop`、`tar`、`xz2`、`winreg`、`windows-sys` 等）；
//! 3. 双端薄壳（`src-tauri` 与 `crates/yezi-gpui`）严禁在 `Cargo.toml` 中直接声明 `rusqlite` 或 `reqwest`；
//! 4. 跨端核心 DTO（`DownloadState`、`DownloadProgressPayload`、`InstallScope`、`InstallMode`）的 JSON 线缆契约保持稳定。

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/yezi-core must live two levels under workspace root")
        .to_path_buf()
}

fn dependency_keys(manifest_path: &Path) -> Vec<String> {
    let raw = std::fs::read_to_string(manifest_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", manifest_path.display()));
    let parsed: toml::Value = raw
        .parse()
        .unwrap_or_else(|e| panic!("invalid TOML in {}: {e}", manifest_path.display()));
    let mut keys = Vec::new();
    for section in ["dependencies", "build-dependencies"] {
        if let Some(tbl) = parsed.get(section).and_then(toml::Value::as_table) {
            keys.extend(tbl.keys().cloned());
        }
    }
    if let Some(targets) = parsed.get("target").and_then(toml::Value::as_table) {
        for target_cfg in targets.values() {
            for section in ["dependencies", "build-dependencies"] {
                if let Some(tbl) = target_cfg.get(section).and_then(toml::Value::as_table) {
                    keys.extend(tbl.keys().cloned());
                }
            }
        }
    }
    keys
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
        "crates/yezi-recommend/Cargo.toml",
        "crates/yezi-catalog/Cargo.toml",
        "crates/yezi-core/Cargo.toml",
    ] {
        let deps = dependency_keys(&root.join(core_manifest));
        for forbidden in [
            "tauri",
            "tauri-build",
            "tauri-plugin-log",
            "tauri-plugin-updater",
            "gpui",
            "gpui-platform",
            "gpui-component",
            "rfd",
        ] {
            assert!(
                !deps.iter().any(|d| d == forbidden),
                "`{core_manifest}` must not depend on shell/UI crate `{forbidden}`"
            );
        }
    }
}

#[test]
fn mobile_universal_foundation_crates_have_no_db_http_or_desktop_os_deps() {
    let root = workspace_root();
    for manifest in [
        "crates/yezi-model/Cargo.toml",
        "crates/yezi-assets/Cargo.toml",
    ] {
        let deps = dependency_keys(&root.join(manifest));
        for forbidden in [
            "rusqlite",
            "reqwest",
            "tokio",
            "windows-sys",
            "winreg",
            "xz2",
            "tar",
            "yezi-scanner",
            "yezi-desktop",
        ] {
            assert!(
                !deps.iter().any(|d| d == forbidden),
                "universal crate `{manifest}` must not depend on `{forbidden}` (keep iOS/Android clean)"
            );
        }
    }
}

#[test]
fn mobile_universal_layer_crates_never_depend_on_desktop_only_crates() {
    let root = workspace_root();

    let net_deps = dependency_keys(&root.join("crates/yezi-net/Cargo.toml"));
    for forbidden in ["rusqlite", "yezi-scanner", "yezi-desktop", "tar", "xz2"] {
        assert!(
            !net_deps.iter().any(|d| d == forbidden),
            "yezi-net must not depend on `{forbidden}`"
        );
    }

    let db_deps = dependency_keys(&root.join("crates/yezi-db/Cargo.toml"));
    for forbidden in [
        "tokio",
        "yezi-scanner",
        "yezi-desktop",
        "windows-sys",
        "winreg",
        "tar",
        "xz2",
    ] {
        assert!(
            !db_deps.iter().any(|d| d == forbidden),
            "yezi-db must stay mobile-universal without `{forbidden}`"
        );
    }

    let rec_deps = dependency_keys(&root.join("crates/yezi-recommend/Cargo.toml"));
    for forbidden in [
        "reqwest",
        "tokio",
        "yezi-scanner",
        "yezi-desktop",
        "windows-sys",
        "winreg",
        "tar",
        "xz2",
    ] {
        assert!(
            !rec_deps.iter().any(|d| d == forbidden),
            "yezi-recommend must stay pure local engine without `{forbidden}`"
        );
    }

    let catalog_deps = dependency_keys(&root.join("crates/yezi-catalog/Cargo.toml"));
    for forbidden in [
        "yezi-scanner",
        "yezi-desktop",
        "windows-sys",
        "winreg",
        "tar",
        "xz2",
    ] {
        assert!(
            !catalog_deps.iter().any(|d| d == forbidden),
            "yezi-catalog must stay mobile-universal without `{forbidden}`"
        );
    }

    let core_deps = dependency_keys(&root.join("crates/yezi-core/Cargo.toml"));
    for forbidden in ["windows-sys", "winreg", "tar", "xz2"] {
        assert!(
            !core_deps.iter().any(|d| d == forbidden),
            "yezi-core must route OS-specific and archive ops through yezi-desktop without `{forbidden}`"
        );
    }
}

#[test]
fn desktop_scanner_crate_has_no_db_or_http_deps() {
    let root = workspace_root();
    let deps = dependency_keys(&root.join("crates/yezi-scanner/Cargo.toml"));
    for forbidden in ["rusqlite", "reqwest", "tokio"] {
        assert!(
            !deps.iter().any(|d| d == forbidden),
            "yezi-scanner must stay pure filesystem/registry scanner without `{forbidden}`"
        );
    }
}

#[test]
fn core_sources_never_branch_on_tauri_or_gpui_features() {
    let root = workspace_root();
    let mut files = Vec::new();
    for dir in [
        "crates/yezi-model/src",
        "crates/yezi-assets/src",
        "crates/yezi-scanner/src",
        "crates/yezi-net/src",
        "crates/yezi-db/src",
        "crates/yezi-desktop/src",
        "crates/yezi-recommend/src",
        "crates/yezi-catalog/src",
        "crates/yezi-core/src",
    ] {
        visit_rs_files(&root.join(dir), &mut files);
    }
    assert!(!files.is_empty(), "expected Rust sources in core crates");

    for path in files {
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
fn thin_shells_never_depend_directly_on_db_or_http_clients() {
    let root = workspace_root();
    for shell_manifest in ["src-tauri/Cargo.toml", "crates/yezi-gpui/Cargo.toml"] {
        let full = root.join(shell_manifest);
        let deps = dependency_keys(&full);
        for forbidden in ["rusqlite", "reqwest"] {
            assert!(
                !deps.iter().any(|d| d == forbidden),
                "thin shell `{shell_manifest}` must not depend directly on `{forbidden}` (route through yezi-core)"
            );
        }
    }
}

#[test]
fn wire_dto_json_contracts_stay_backward_compatible() {
    use yezi_core::models::{DownloadProgressPayload, DownloadState, InstallMode, InstallScope};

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

    assert_eq!(
        serde_json::to_string(&InstallMode::Update).unwrap(),
        "\"update\""
    );
    assert_eq!(
        serde_json::to_string(&InstallScope::YeziPortable).unwrap(),
        "\"yezi_portable\""
    );
}
