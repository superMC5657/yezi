# Issue 01: 分支基线、仓库瘦身与 `yezi-core` 机械迁移

Status: done
Blocked by: none

## Summary

在 `gpui` 分支打基线标签、生成对照账本，删除 Tauri 壳 / React / Live Demo / Node 工具链，建立 Cargo Workspace，并以「先纯重命名、后机械去 Tauri」两步把 `src-tauri/src/**` 迁为 `crates/yezi-core/src/**`，使 `yezi-core` 零 Tauri 依赖编译通过、基线 Rust 测试全部通过。

## Scope

- Allowed to modify:
  - 仓库根：`Cargo.toml`（新建 Workspace）、`config.toml`（自 `src-tauri/config.toml` 迁入）、`.gitignore`、`.github/workflows/**`、`AGENTS.md`、`README.md`、`README.zh-CN.md`、`CONTRIBUTING.md`（仅开发命令与目录说明）
  - `crates/yezi-core/**`、`crates/yezi-gpui/Cargo.toml`、`crates/yezi-gpui/src/main.rs`（最小占位）、`crates/yezi-gpui/locales/**`
  - `packaging/icons/**`、`packaging/windows/**`
  - `.scratch/gpui-migration/parity-ledger.md`（新建）
  - 删除：`src/`、`src-tauri/`（迁出后）、`index.html`、`vite.config.ts`、`vite.demo.config.ts`、`vitest.config.ts`、`tsconfig.json`、`package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`、`dist/`、`scripts/`、`.github/workflows/deploy-demo.yml`、`.github/workflows/release-tauri.yml`
- Do not modify:
  - 业务语义（本 Issue 只做搬迁与签名级去 Tauri，不重写逻辑）
  - `docs/adr/**`（历史 ADR 不改写）

## Implementation Details

1. **基线与账本（第一个提交之前完成）**：
   - 在分叉点打标签 `gpui-baseline` 并推送；
   - 生成 `.scratch/gpui-migration/parity-ledger.md`：
     - 重命名映射表（`src-tauri/src/<p>` → `crates/yezi-core/src/<p>`，`commands/<f>` → `services/<f>`，`src/locales/*` → `crates/yezi-gpui/locales/*` 等）；
     - 视图/组件账本：`gpui-baseline:src/` 下每个视图、组件、hook、`services/*`、`app/selectors*` → 目标 Group/Issue；
     - 测试账本：`gpui-baseline` 全部 165 个 `src/**/*.test.ts(x)`，每行含「目标 Issue / Rust 测试名」或「失效原因（WebView、JSON-IPC、Demo mock、源码扫描）」列，初始状态 `todo`。
2. **纯重命名提交（零内容修改）**：
   - `git mv src-tauri/src crates/yezi-core/src`，随后 `git mv crates/yezi-core/src/commands crates/yezi-core/src/services`；
   - `git mv src-tauri/tests crates/yezi-core/tests`、`git mv src-tauri/config.toml config.toml`、`git mv src/locales crates/yezi-gpui/locales`；
   - `git mv src-tauri/icons packaging/icons`、`git mv src-tauri/nsis/installer.nsi packaging/windows/installer.nsi`、`git mv app-icon.svg app-icon-small.svg packaging/icons/source/`；
   - `tests/fixtures/draft-validation-cases.json` 若被 Rust 测试引用则迁入 `crates/yezi-core/tests/fixtures/`，否则在测试账本中标注其 TS 消费者。
   - 该提交必须让 `git log --follow` 与 `git merge main` 的重命名检测可追踪（提交信息注明「pure rename」）。
3. **删除提交**：删除 Scope 中列出的 Web / Tauri / Node / Demo 文件与 `src-tauri/{Cargo.toml,Cargo.lock,build.rs,tauri.conf.json,capabilities,gen}`；在删除前把 `tauri.conf.json` 中的 `identifier`、`productName`、窗口尺寸、`plugins.updater.{pubkey,endpoints}`、NSIS 配置抄入 `parity-ledger.md` 的「Tauri 配置快照」节，供 Group 1 Issue 05 与 Group 6 使用。
4. **Workspace（`Cargo.toml`）**：
   - `resolver = "2"`，`members = ["crates/yezi-core", "crates/yezi-gpui"]`（`xtask` 在 Group 6 加入）；
   - `[workspace.package]`：`version = "0.2.4"`、`edition = "2021"`、`license = "GPL-3.0-only"`；
   - `[workspace.dependencies]` 收口共享依赖（`serde`、`serde_json`、`tokio`、`reqwest`、`rusqlite`、`semver`、`time`、`sha2`、`hex`、`regex`、`zip`、`tar`、`flate2`、`xz2`、`futures-util`、`urlencoding`、`toml`、`thiserror`、`log`、`winreg`、`windows-sys`、`tempfile`）；`rfd` 不进入 `yezi-core`；
   - 保留基线 `[profile.release]`（`lto = "thin"`、`codegen-units = 1`、`strip = "symbols"`）。
5. **机械去 Tauri（后续提交，签名级改造）**：
   - `services/*.rs`：删除 `#[tauri::command]` 属性；`State<'_, AppState>` → `&AppState`；需要发事件的 `AppHandle` 参数 → `&EventHub`（本 Issue 新建最小 `events.rs`：`CoreEvent` 10 变体 + `EventHub { emit, subscribe }`，语义完善在 Issue 02）；`app_handle.state::<AppState>()` 跨闭包取状态 → 调用方传入 `Arc<AppState>`；
   - `icons/fetch.rs`、`icons/lanes.rs`、`installer/downloader_http.rs`、`models.rs`、`services/updates_check.rs`：`emit("yezi://…")` → `hub.emit(CoreEvent::…)`；`updates_check.rs` 的 `serde_json::json!` 进度/完成载荷改为强类型结构体；
   - `github/affinity/sync.rs`：`tauri::async_runtime::spawn` → `tokio::spawn`；
   - `lib.rs`：删除 `run()`、`invoke_handler`、Tauri 插件挂载；`setup` 闭包内的启动序列原样移入 `runtime.rs` 的 `pub(crate) fn bootstrap_legacy_sequence(...)` 草稿函数（Issue 02 正式化）；
   - `z_log.rs`：删除 `init()`（tauri-plugin-log）、`zlog_get_dir(AppHandle)`、`zlog_export_bundle(AppHandle)`、WebView 日志转发；保留纯函数（Issue 04 补齐独立日志器）；
   - `window_size.rs`：删除 `apply_startup_size` / `on_window_event` 等 Tauri 钩子，保留纯函数（Issue 04 补齐编排）；
   - `services/settings.rs::select_folder`、`services/history.rs` 与 `z_log.rs` 中的 `rfd` 调用：改为接收调用方提供的路径参数（对话框由 GPUI 层负责）；
   - `config/mod.rs`：`include_str!` 指向根 `config.toml`（`../../../../config.toml`），`catalog.json` 解析保持 ADR-0034 规则，在 `crates/yezi-core` 的 `CARGO_MANIFEST_DIR` 下测试可用。
6. **`crates/yezi-gpui` 占位**：`[[bin]] name = "yezi"`，`main.rs` 仅打印版本，确保 Workspace 可构建。
7. **CI 与文档最小同步**：
   - `.github/workflows/ci.yml` 改为纯 Cargo：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（Linux 依赖暂留基础 `pkg-config`/`libssl-dev`，GPUI 图形依赖在 Group 2 Issue 01 补齐）；
   - `AGENTS.md`：删除「IPC Naming Convention」整节与 Live Demo 描述，计数规则改为「由 `yezi-gpui` 守卫测试强制（Group 2 Issue 03/04）」；README 开发命令改为 Cargo，移除 `pnpm` 与 Live Demo 构建说明（README 图片路径改为 `packaging/icons/128x128@2x.png`）。

## Acceptance Criteria

- [x] 标签 `gpui-baseline` 存在；`parity-ledger.md` 含重命名映射、Tauri 配置快照、视图账本与 165 行测试账本。（注：实测 `gpui-baseline` 上 `src/**/*.test.ts(x)` 共 158 个，已全量逐行录入）
- [x] 纯重命名提交 `git show --stat -M` 全部显示为 `R100`（或 ≥ 95% 相似度）。
- [x] `cargo tree -p yezi-core -e normal` 无 `tauri*` / `wry` / `tao` / `rfd`；仓库无 `src/`、`src-tauri/`、`package.json`、`pnpm-lock.yaml`、`vite*.ts`。
- [x] `cargo test --workspace` 通过，`#[test]` + `#[tokio::test]` 总数不少于基线 `src-tauri`（迁移中删除的 Tauri 钩子测试需在 PR 描述中逐条列出并说明替代测试位置）。
- [x] `cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets -- -D warnings` 零警告。

## Comments

- **Baseline facts (`gpui-baseline` = `3ce119d`)**:
  - `src/**/*.test.ts(x)`: 158 files (all recorded in `.scratch/gpui-migration/parity-ledger.md`).
  - `src/` non-test files: 238 files (all recorded in `.scratch/gpui-migration/parity-ledger.md`).
  - `src-tauri/` `#[tauri::command]`: 111 functions across `src-tauri/src/commands/` + `z_log.rs`.
  - `src-tauri/` `#[test]` / `#[tokio::test]`: 1002 lines.
- **Nuances & implementation notes**:
  - `src/data/builtin-alternatives.json` was embedded via `include_str!` in `github/alternatives.rs`, so it was restored from `gpui-baseline` into `crates/yezi-core/src/github/builtin-alternatives.json` in Commit 4 and updated in `parity-ledger.md`.
  - `tests/fixtures/draft-validation-cases.json` (used by `db/custom_apps_tests.rs`) was moved in Commit 2 to `crates/yezi-core/tests/fixtures/draft-validation-cases.json`.
  - `config.toml` `[catalog].local_path` was updated from `../catalog.json` to `catalog.json` alongside moving `config.toml` to repo root; `CatalogConfig::resolve_local_path` adds a `#[cfg(test)]` fallback relative to `CARGO_MANIFEST_DIR/../..` so tests work from `crates/yezi-core`.
  - Zero `#[test]` / `#[tokio::test]` items were deleted from `yezi-core`; `z_log_tests.rs::test_domain_tags_trace_and_wide_event` dropped only the 5 assertions for `resolve_webview_tag_and_body`, and `crates/yezi-core/src/events.rs` added 1 new unit test (`1003` total in `crates/yezi-core/`, plus `1` in `crates/yezi-gpui/`).
- **Verification**:
  - `cargo tree -p yezi-core -e normal` contains no `tauri*`, `wry`, `tao`, `rfd`, or `gpui*`.
  - `cargo fmt --all -- --check`: passed.
  - `cargo clippy --workspace --all-targets -- -D warnings`: passed (0 warnings).
  - `cargo test --workspace`: `yezi-core` 998 passed, 0 failed, 3 ignored; `yezi-gpui` 1 passed, 0 failed.
