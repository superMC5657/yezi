# Issue 05: 统一引擎、下载/卸载收口与 `services/installer_*` 瘦身

Status: resolved
Blocked by: 03, 04

## Summary

在 `crates/yezi-core/src/installer/` 中完成 `engine.rs`、`download.rs`、`uninstall.rs` 与 `InstallLockRegistry` 的单组件收口，补充端到端集成测试 `engine_e2e_tests.rs`，将 `services/installer_{install,download,uninstall}.rs` 瘦身为薄领域入口，解除 `services/scanner.rs` 对卸载服务的横向耦合，并在 `InstallerFacade::install_app` 透传 `mode: Option<InstallMode>`。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/installer/engine.rs`（新建）
  - `crates/yezi-core/src/installer/engine_e2e_tests.rs`（新建）
  - `crates/yezi-core/src/installer/download.rs`（新建）
  - `crates/yezi-core/src/installer/uninstall.rs`（取代 `executor_uninstall.rs`）
  - `crates/yezi-core/src/installer/executor_uninstall.rs`（移除）
  - `crates/yezi-core/src/installer/downloader_http.rs`
  - `crates/yezi-core/src/installer/mod.rs`
  - `crates/yezi-core/src/runtime.rs`、`crates/yezi-core/src/lib.rs`、`crates/yezi-core/src/z_log.rs`
  - `crates/yezi-core/src/services/installer_install.rs`
  - `crates/yezi-core/src/services/installer_download.rs`
  - `crates/yezi-core/src/services/installer_uninstall.rs`
  - `crates/yezi-core/src/services/scanner.rs`
  - `crates/yezi-core/src/services/facades.rs`
  - `crates/yezi-core/src/scanner/{macos.rs,scan_dirs.rs}`
- Do not modify:
  - `crates/yezi-gpui/**`（若 `InstallerFacade::install_app` 签名变更，本 Issue 可同步调整调用点的最小编译适配 `None`，完整语义透传与测试留给 Issue 06）

## Implementation Details

1. **参考基线**：对标 `git show 6d14c8ad:src-tauri/src/installer/{engine.rs,engine_e2e_tests.rs,download.rs,uninstall.rs,downloader_http.rs}` 与 `commands/{installer_*,scanner.rs}`，同时完整保留 `gpui` 的核心架构约束：
   - **无 Tauri 依赖**：进度发射走 `state.emit(CoreEvent::DownloadProgress(...))`；
   - **保留 `gpui` 复审加固（`e3917408`）**：`install_app` 退出时必须向 `DownloadRegistry` 写入终态快照（`finalize_snapshot`），异步任务在 `state.scope` 内受控取消；
   - **新增 `InstallLockRegistry`**：挂载于 `AppState`，按规范 `app_id` 防同一应用的并发安装/更新/卸载重入。
2. **统一引擎收口（`installer/{engine,download,uninstall}.rs`）**：
   - `download.rs` 收口资产选择（接入 `plan.rs` 亲和选包）、SHA-256 校验、未校验资产拦截与镜像回退（严禁取消后回退镜像）。
   - `engine.rs` 串联读取既有 `InstalledApp` → `plan` → 下载与 PE 嗅探 → 发射 `installing` 阶段文案 → `inplace` / `portable` / `platform` 执行 → 更新 `installed_apps`（含 `install_scope`）与 `update_results` 快照对齐。
   - `uninstall.rs` 按 `install_scope` 执行非破坏性卸载（共享目录仅删单文件、便携目录按清单清理、外部包管理器目录不暴力删除）。
3. **服务与门面瘦身**：
   - `services/installer_{install,download,uninstall}.rs` 仅做入参归一化与委派 `installer::{engine,download,uninstall}`。
   - `services/scanner.rs` 改调用 `installer::paths` / `installer::uninstall` 公共原语，彻底消除对 `services/installer_uninstall.rs` 的横向依赖。
   - `InstallerFacade::install_app` 新增 `mode: Option<InstallMode>` 参数。
   - `z_log.rs` 同步新增的宽事件/脱敏支持（对标 `df4630dd:src-tauri/src/z_log.rs`）。

## Acceptance Criteria

- [x] `executor_uninstall.rs` 已移除；`services/scanner.rs` 不再引用 `services/installer_uninstall`；
- [x] `engine_e2e_tests.rs` 全部通过，端到端覆盖：单体便携工具（`jbgit`）原地更新、便携目录保留用户配置、外部安装器保留原路径、macOS `.app` 与 Linux AppImage 原地更新、Scoop/Homebrew 保护、非破坏性卸载与并发锁互斥；
- [x] `DownloadRegistry` 终态快照与 `CoreEvent::DownloadProgress` 既有测试保持全部通过；
- [x] `cargo test -p yezi-core` 与 `cargo clippy --workspace --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `dc2d168`, `6b44db0` (zip-slip guard in `f2e1812`).
