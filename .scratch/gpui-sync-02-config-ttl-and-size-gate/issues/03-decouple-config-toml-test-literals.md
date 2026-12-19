# Issue 03: 全仓测试与 `config.toml` 字面量解耦

Status: resolved
Blocked by: 01, 02

## Summary

移植 `f1840dce`（及 `75eb5895` 格式/clippy 清理）的测试解耦改造，消除 `yezi-core` 与 `yezi-gpui` 单元测试中对根 `config.toml` 具体字面量（镜像域名、收录仓库 URL、协议白名单数量、TTL 数值、最小体积阈值等）的硬编码断言，确保维护者调整 `config.toml` 默认值时不会触发无关测试误报。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/config/tests.rs`
  - `crates/yezi-core/src/services/catalog_custom.rs`
  - `crates/yezi-core/src/services/settings.rs`
  - `crates/yezi-core/src/db/custom_apps_tests.rs`
  - `crates/yezi-core/src/github/detail_assets.rs`
  - `crates/yezi-core/src/installer/downloader_http.rs`
  - `crates/yezi-core/src/launchpad/tests.rs`
  - `crates/yezi-core/src/mirror.rs`
  - `crates/yezi-core/src/proxy/mod.rs`
  - `crates/yezi-core/src/release_assets/eval_tests.rs`
  - `crates/yezi-core/src/trends/tests.rs`
  - `crates/yezi-core/src/userdata/tests.rs`
  - `crates/yezi-gpui/src/views/settings/client_update_row.rs`（测试段）
  - `crates/yezi-gpui/src/modals/share_badge.rs` & `utils/share_badge.rs`（测试段，如存在 `yezi-webx.pages.dev` 等硬编码断言）
- Do not modify:
  - 生产业务逻辑行为（本 Issue 仅改造测试断言与少量测试辅助读取）

## Implementation Details

1. **参考基线**：逐文件对照 `git show f1840dce` 中 `src-tauri/src/` 下的全部测试文件改动，同步至 `crates/yezi-core/src/` 对应路径。
2. **核心解耦口径**：
   - 镜像域名与前缀：从 `crate::mirror::default_mirror_url()` / `crate::proxy::default_mirror_host()` 动态获取，而非硬编码 `"gh-proxy.com"` 或 `DEFAULT_GH_PROXY`。
   - 趋势主机名：从 `crate::proxy::trend_host()` 动态获取。
   - 协议白名单与 Issue URL：从 `db::custom_apps::resolve_license_gate()` 与 `config::get_project_config().catalog.submit_issue_url` 读取。
   - `config/tests.rs`：验证结构不变量（如锁定路径真实存在于 `ProjectConfig` 树中、合法 URL 校验、模板渲染与覆写守卫），而非把 `config.toml` 当前值复制粘贴到断言里。
   - `yezi-gpui`：核查 `client_update_row.rs`、`share_badge.rs`、`utils/share_badge.rs`、`utils/launchpad_submit.rs` 等测试，从 `yezi_core::config::get_project_config()` 读取 `[site].web_base_url` / `[site].app_repo` 等动态期望。

## Acceptance Criteria

- [x] `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` 全部通过；
- [x] `rg -n "gh-proxy\.com|37\)" crates/yezi-core/src/` 中不再残留脆弱的 `config.toml` 默认值硬编码测试断言（显式测试自定义镜像 URL 除外）。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `56c3d17`, `fbd3e42`.
