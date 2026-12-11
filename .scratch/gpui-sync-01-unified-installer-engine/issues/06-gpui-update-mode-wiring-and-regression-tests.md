# Issue 06: GPUI 前端 `InstallMode` 透传、门禁重试与回归测试

Status: resolved
Blocked by: 05

## Summary

将 `yezi-gpui` 的安装、更新、批量更新与安全门禁重试全链路接入 `InstallMode`（`Install` / `Update`），确保「我的应用」与「应用详情」触发更新时向 `yezi-core` 精准传递 `InstallMode::Update`，新装传递 `InstallMode::Install`，并补齐对应的 GPUI 单元测试。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/stores/app_store/install.rs`
  - `crates/yezi-gpui/src/stores/tests.rs`
  - `crates/yezi-gpui/src/modals/install_confirm.rs`（如有上下文结构对齐需要）
  - `crates/yezi-gpui/src/views/installed/mod.rs`、`installed_row.rs`、`download_task_row.rs`（如展示或触发点需透传 `is_update`）
  - `crates/yezi-gpui/src/modals/app_detail/install_actions.rs`（核验已安装应用的更新入口是否传 `is_update = true`）
  - `crates/yezi-gpui/locales/{en-US,zh-CN}.json`（若新增状态/错误文案键，保持双语精确对齐）
- Do not modify:
  - `crates/yezi-core/**`

## Implementation Details

1. **`AppStore` 透传 `InstallMode`（`stores/app_store/install.rs`）**：
   - `install_app_with_options` 根据 `is_update` 构造 `InstallMode::Update` 或 `InstallMode::Install`，调用 `core.installer().install_app(..., Some(install_mode))`。
   - `update_all_apps` 批量循环中向 `core.installer().install_app` 显式传入 `Some(InstallMode::Update)`。
   - `InstallConfirmKind::UnverifiedAsset` 确认重试后继续沿用原 `is_update` 对应的 `InstallMode`，不丢失更新上下文。
   - 失败任务在「下载」分页点击「重试」时，根据 `DownloadTaskMode::Update` / `Install` 还原对应的 `InstallMode`。
2. **入口核验**：
   - 核查 `AppDetailModal`（`install_actions.rs`）、`InstalledView`（单条更新 / 全部更新）、`AppCard`（`InstallActionButton` 处于可更新状态点击）与 `DeepLinkRouter`（`yezi://install/{id}` 走 `InstallMode::Install`），确保没有漏传 `is_update = true` 的更新入口。
3. **进度与错误反馈**：
   - 确保后端原地更新 / 文件占用 / 外部包管理器保护 / 格式不匹配等明确错误文案在 Toast 与 `DownloadTaskRow` 中原样清晰呈现，不引入多余弹窗（符合 `docs/notifications.md`）。

## Acceptance Criteria

- [x] `AppStore` 单应用更新、批量更新、未校验门禁确认重试与下载失败重试均传递 `InstallMode::Update`；首次安装与 `yezi://install/{id}` 深链传递 `InstallMode::Install`；
- [x] 新增 GPUI 单元测试覆盖更新模式传递、门禁重试上下文保留与 `InstalledApp.install_scope` 消费；
- [x] `cargo test -p yezi-gpui`、`cargo clippy --workspace --all-targets -- -D warnings` 与 `cargo fmt --all -- --check` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `dc2d168`, `6b44db0` (zip-slip guard in `f2e1812`).
