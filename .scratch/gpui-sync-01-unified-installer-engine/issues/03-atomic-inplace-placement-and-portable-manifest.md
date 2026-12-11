# Issue 03: 原子原地落盘引擎与便携清单数据保留

Status: resolved
Blocked by: 02

## Summary

新建 `crates/yezi-core/src/installer/inplace.rs`（含 `inplace_tests.rs`），并将 `executor_portable.rs` 重构收口为 `installer/portable.rs`，实现单文件原子替换、归档提取单二进制、ZIP 统一剥离单层顶目录、基于 `.yezi-manifest.json` 的便携用户数据保留与失败回滚，同时保持跨平台 zip-slip 路径穿越守卫。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/installer/inplace.rs`（新建）
  - `crates/yezi-core/src/installer/inplace_tests.rs`（新建）
  - `crates/yezi-core/src/installer/portable.rs`（由 `executor_portable.rs` 重命名升级）
  - `crates/yezi-core/src/installer/executor_portable.rs`（移除）
  - `crates/yezi-core/src/installer/executor_portable_tests.rs`
  - `crates/yezi-core/src/installer/mod.rs`
- Do not modify:
  - `crates/yezi-gpui/**`

## Implementation Details

1. **参考基线**：对标 `git show 6d14c8ad:src-tauri/src/installer/inplace.rs`、`inplace_tests.rs`、`portable.rs` 与 `executor_portable_tests.rs`。
2. **原子原地落盘引擎（`installer/inplace.rs`）**：
   - `atomic_swap_file`：将新二进制先落入同目录临时文件、同步权限位（Unix `0o755` / 保留原文件位）、经备份与原子重命名替换目标文件；替换失败自动恢复旧文件，Windows 占用冲突返回清晰提示。
   - 归档内单二进制提取：针对共享目录中的单体工具（如 `D:\bin\jbgit.exe`、`~/.local/bin/jbgit`），从 ZIP / Tarball 中定位匹配可执行体并仅替换目标单文件，绝不动共享目录内其他文件。
   - **`.yezi-manifest.json` 便携目录增量同步**：记录由 YeZi 解压写入的文件清单；原地更新便携专属目录时，仅覆盖/清理旧清单内的发行文件，完整保留用户自建的 `config.yaml`、`data/`、`settings.json` 等文件；失败时从备份回滚。
   - 软链安全守卫：拒绝通过符号链接逃逸目标根目录写入或删除。
3. **便携解包器（`installer/portable.rs`）**：
   - 完整保留 `f2e18129` 与 `6d14c8ad` 的跨平台 zip-slip 守卫（拦截 `../`、反斜杠穿越与盘符绝对路径）。
   - 统一 ZIP 与 Tarball 的单层顶目录剥离逻辑、可执行位设置与便携目录清单写入。

## Acceptance Criteria

- [x] `cargo test -p yezi-core installer::inplace` 与 `cargo test -p yezi-core installer::portable`（含 `executor_portable_tests`）全部通过；
- [x] 单测验证：用户自定义便携配置在原地更新后完整保留、共享目录内无关文件零改动、更新中途异常可完整回滚、zip-slip 恶意压缩包在全平台被拦截；
- [x] `cargo clippy -p yezi-core --all-targets -- -D warnings` 无新增告警。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `dc2d168`, `6b44db0` (zip-slip guard in `f2e1812`).
