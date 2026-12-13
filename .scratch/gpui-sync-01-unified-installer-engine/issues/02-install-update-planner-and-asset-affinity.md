# Issue 02: 统一安装/更新规划器与资产形态亲和选包

Status: resolved
Blocked by: 01

## Summary

在 `crates/yezi-core/src/installer/` 引入纯跨平台规划器 `plan.rs`（含完整单元测试 `plan_tests.rs`）并升级 `paths.rs`，统一负责既有安装布局识别、共享目录 vs 专属目录判定、外部包管理器（Scoop / Homebrew）保护、更新资产形态亲和选包与最终 `InstallPlan` 决策。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/installer/plan.rs`（新建）
  - `crates/yezi-core/src/installer/plan_tests.rs`（新建）
  - `crates/yezi-core/src/installer/paths.rs`
  - `crates/yezi-core/src/installer/paths_tests.rs`
  - `crates/yezi-core/src/installer/mod.rs`
- Do not modify:
  - `crates/yezi-core/src/services/**`
  - `crates/yezi-gpui/**`

## Implementation Details

1. **参考基线**：对标 `git show 6d14c8ad:src-tauri/src/installer/plan.rs`、`plan_tests.rs` 与 `paths.rs`（已包含 `9d098a38` 代码审查修复与 `6d14c8ad` 原始路径分隔符保留修复）。
2. **核心规划能力（`installer/plan.rs`）**：
   - 纯函数式规划入口：基于 `(existing: Option<&InstalledApp>, mode: InstallMode, asset: &ReleaseAsset, pe_hint, host_os, portable_base_dir, custom_dir)` 输出强类型 `InstallPlan`。
   - **布局与归属识别**：识别 `YeziPortable`、`CustomDir`、`SharedBinDir`（如 `D:\bin`、`~/.local/bin`）、`MacAppBundle`、`LinuxAppImage`、`SystemInstaller` 与 `ExternalPm`（NodePm / Scoop `scoop/apps/*/current` / Homebrew Cellar）。
   - **外部包管理器保护**：命中 Scoop 或 Homebrew 托管目录时拒绝覆盖写入并返回清晰的可读错误，引导用户使用原包管理器更新。
   - **更新资产形态亲和选包**：在 `mode == InstallMode::Update` 且未显式指定 `asset_name` 时，按既有安装形态对候选 `ReleaseAsset` 施加亲和加权/约束（如便携/单体优先匹配同类便携包，避免退化为系统安装向导导致双份安装）。
3. **路径工具收口（`installer/paths.rs`）**：
   - 同步跨平台路径归一化、原始路径分隔符保留（Windows `\` / Unix `/`）、共享二进制目录识别与安全归属判定，避免在 Linux 主机上跑 Windows 路径单测时发生分隔符漂移。

## Acceptance Criteria

- [x] `installer/plan.rs` 零阻塞 I/O 或全局状态依赖，全部跨平台分支（Windows / macOS / Linux）在任意宿主机均可运行单测；
- [x] `cargo test -p yezi-core installer::plan` 与 `cargo test -p yezi-core installer::paths` 全部通过（覆盖新装、原地更新、共享目录保护、Scoop/Homebrew 保护、资产形态亲和选包与跨平台路径分隔符）；
- [x] `cargo clippy -p yezi-core --all-targets -- -D warnings` 无新增告警。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `dc2d168`, `6b44db0` (zip-slip guard in `f2e1812`).
