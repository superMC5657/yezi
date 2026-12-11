# Issue 04: Windows / macOS / Linux 跨平台安装与更新执行器

Status: resolved
Blocked by: 02, 03

## Summary

将旧的 `executor.rs` 与 `executor_{windows,macos,linux}.rs` 收敛为结构化的 `crates/yezi-core/src/installer/platform/{mod,windows,macos,linux}.rs`，修复三端安装与更新缺口（Windows MSIX 与 CLI 快捷方式策略、macOS 目标感知 `.app` 原地替换与 `~/Applications` 降级、Linux AppImage 托管安装/原地更新与 `rpm -U`、外部安装器后置路径保留与版本核验）。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/installer/platform/mod.rs`（新建）
  - `crates/yezi-core/src/installer/platform/windows.rs`（新建）
  - `crates/yezi-core/src/installer/platform/macos.rs`（新建）
  - `crates/yezi-core/src/installer/platform/linux.rs`（新建）
  - `crates/yezi-core/src/installer/executor.rs`（移除）
  - `crates/yezi-core/src/installer/executor_windows.rs`（移除）
  - `crates/yezi-core/src/installer/executor_macos.rs`（移除）
  - `crates/yezi-core/src/installer/executor_linux.rs`（移除）
  - `crates/yezi-core/src/installer/mod.rs`
  - `crates/yezi-core/src/installer/tests.rs`
- Do not modify:
  - `crates/yezi-gpui/**`

## Implementation Details

1. **参考基线**：对标 `git show 6d14c8ad:src-tauri/src/installer/platform/{mod,windows,macos,linux}.rs` 与 `tests.rs`。
2. **Windows 执行器（`platform/windows.rs`）**：
   - 支持 `.msi`、`setup_exe`、`.msix`（经 PowerShell `Add-AppxPackage` 安装，避免直接 `Command::new("*.msix")` 失败）与单体便携 `.exe`（按 `InstallPlan` 走 `inplace` 落盘，不再当作安装向导阻塞运行）。
   - CLI / CUI 工具不误建桌面快捷方式；外部安装器完成后若路径嗅探为空，保留既有有效 `install_path` 不冲刷。
3. **macOS 执行器（`platform/macos.rs`）**：
   - `.dmg` / `.app.zip` / `.app.tar.gz` 支持按目标 `.app` 路径原地原子替换；首次安装 `/Applications` 无写权限时按 ADR-0004 自动降级至 `~/Applications`。
   - `.pkg` 使用 `open -W` 并保留既有有效 `install_path` 兜底；支持单文件与便携包原地更新。
4. **Linux 执行器（`platform/linux.rs`）**：
   - **AppImage**：首次安装复制至托管便携目录（默认 `~/.local/bin/yezi-apps/<owner>-<repo>/<clean>.AppImage`）并设 `0o755`，绝不在安装流程中阻塞启动 AppImage；原地更新经 `atomic_swap_file` 保持原路径与文件名不变，避免 `.desktop` 断链。
   - **DEB / RPM**：DEB 保持 `pkexec dpkg -i` + `dpkg -L` / `dpkg-query`；RPM 修正为 `pkexec rpm -U`（支持新装与原地升级）+ `rpm -ql` / `rpm -q`。
5. **共享抽象（`platform/mod.rs`）**：
   - 统一 `InstallExecutionOutcome` 与跨平台参数构造纯函数，确保 Windows / macOS / Linux 核心策略逻辑可在任意平台通过单元测试覆盖。

## Acceptance Criteria

- [x] 旧文件 `executor.rs`、`executor_windows.rs`、`executor_macos.rs`、`executor_linux.rs` 已彻底移除且无残留引用；
- [x] `cargo test -p yezi-core installer::platform` 与 `cargo test -p yezi-core installer::tests` 全部通过（含 MSIX 命令构造、`rpm -U` 参数校验、AppImage 托管与原地更新、macOS `~/Applications` 降级与原路径保留）；
- [x] `cargo clippy -p yezi-core --all-targets -- -D warnings` 无新增告警。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `dc2d168`, `6b44db0` (zip-slip guard in `f2e1812`).
