# Issue 14: Refactor — Core & Packaging Deduplication

Status: resolved
Batch: Batch 7 (Cleanup & Dedup；与 `13` 无文件重叠，可并行或 `13 → 14`)
Severity: Low (S-33)
Exclusive Files:
- `crates/yezi-core/src/icons/cache.rs`
- `crates/yezi-core/src/self_update/verify.rs`
- `crates/yezi-core/src/installer/downloader_http.rs`（或抽取共享 `TempFileGuard`）
- `packaging/windows/utils.nsh`
- `xtask/src/bundle.rs`

## Findings

1. **`yezi-core` 重复手写基础设施**（S-33）
   - `crates/yezi-core/src/icons/cache.rs:26-80`：已有 `base64` 直接依赖，仍手写一套 base64 解码器。
   - `crates/yezi-core/src/self_update/verify.rs:298-316` 复制了原在 `downloader_http.rs:154-177` 的 `TempFileGuard`。
2. **打包脚本重复代码**（S-33）
   - `packaging/windows/utils.nsh:89-171` 重复实现 `CheckIfAppIsRunningFn` 与 `un.CheckIfAppIsRunningFn`（NSIS 可通过宏复用）。
   - `xtask/src/bundle.rs:546-551, 662-667` 重复声明 Linux hicolor 图标表。

## Acceptance Criteria

- [x] `icons/cache.rs` 改用 workspace `base64` crate，保留原有边界测试用例验证等价性。
- [x] 抽取共用 `TempFileGuard`（或统一模块导出），消除 `self_update/verify.rs` 与 `downloader_http.rs` 重复定义。
- [x] 用 NSIS `!macro` 收拢 `CheckIfAppIsRunningFn`；在 `xtask/src/bundle.rs` 收拢 Linux hicolor 图标常量表。
- [x] `cargo test --workspace` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- `icons/cache.rs`：手写解码器改为 `base64` crate 的 `GeneralPurpose` 引擎（标准字母表、规范填充、允许尾随位，与原实现等价），仍先剔除 ASCII 空白；原边界用例全部保留，并补充空白/尾随位/缺填充/中段填充用例。
- `TempFileGuard` 仅保留 `installer/downloader_http.rs` 中一份（改 `pub(crate)`），`self_update/verify.rs` 复用之，Drop 语义不变。
- `packaging/windows/utils.nsh`：以 `!macro CHECK_IF_APP_IS_RUNNING_FN UN` 生成 `CheckIfAppIsRunningFn` / `un.CheckIfAppIsRunningFn`，仅 `StrLoc`/`UnStrLoc` 按 `!if` 区分，外层调用宏不变。
- `xtask/src/bundle.rs`：AppImage 与 deb 已共用 `LINUX_HICOLOR_ICONS`，去掉 deb 路径中多余别名直接引用常量。
- 本提交同时包含 `cargo fmt` 对 `13` 改动文件（services/facades 等签名折行）的格式化。
- 实测：`cargo fmt --all -- --check`、`cargo test --workspace`（全部通过，0 failed）、`cargo clippy --workspace --all-targets -- -D warnings` 均通过。本机无 `makensis`，未能编译校验 `packaging/windows/installer.nsi`（环境限制）。
