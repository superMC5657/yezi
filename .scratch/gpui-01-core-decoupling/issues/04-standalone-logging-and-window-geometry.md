# Issue 04: 独立滚动日志（`z_log`）与窗口几何（`window_size`）

Status: done
Blocked by: 02

## Summary

为 `yezi-core` 补齐不依赖 `tauri-plugin-log` 的滚动日志器（保留 `docs/logging.md` 全部约定）与框架无关的窗口尺寸编排函数，供 GPUI 启动与关闭钩子直接调用，且与既有 `window_size` 设置键 100% 兼容。

## Scope

- Allowed to modify:
  - `crates/yezi-core/Cargo.toml`（如需轻量滚动写入依赖）
  - `crates/yezi-core/src/z_log.rs`、`crates/yezi-core/src/z_log_tests.rs`
  - `crates/yezi-core/src/window_size.rs`
  - `crates/yezi-core/src/runtime.rs`（bootstrap 第一步接入日志初始化）
- Do not modify:
  - `crates/yezi-gpui/**`

## Implementation Details

1. **日志目录**：`resolve_default_log_dir(identifier)` 与 Tauri `app_log_dir` 一致——Windows `%LOCALAPPDATA%\<id>\logs`、macOS `~/Library/Logs/<id>`、Linux `$XDG_DATA_HOME/<id>/logs` 或 `~/.local/share/<id>/logs`；`<id>` 随通道（`preview` 为 `com.yezi.app.preview`）。
2. **`init_standalone(log_dir: &Path) -> Result<LoggerGuard, LogInitError>`**：
   - 读取 `config::get_project_config().logging`（单文件上限、切片保留数、保留天数、总量上限）；
   - 行格式 `[YYYY-MM-DD HH:MM:SS][LVL][tag] body` 与 `redact` 脱敏管道、`domain_tag` 短标签与基线一致；
   - 噪声 target（`reqwest`、`hyper`、`h2`、`rustls`、`gpui`、`blade`、`wgpu`、`naga`、`cosmic_text`）默认 `Warn`，`YEZI_LOG` 覆写（沿用 `resolve_level` / `parse_level_str`）；
   - `debug_assertions` 下同时写 stdout；
   - 到达单文件上限原子轮转 `yezi.log → yezi.log.1 … .N`，至多保留配置切片数；
   - 重复初始化返回错误而非 panic（测试进程多次 bootstrap 时由 `BootstrapOptions` 跳过）。
3. **诊断导出（路径 API）**：`log_dir(&RuntimePaths) -> PathBuf`；`export_log_bundle(log_dir, dest: &Path) -> Result<PathBuf>` 打包脱敏日志 zip（目标路径由 GPUI `prompt_for_new_path` 提供）。
4. **`install_panic_hook` / `prune`**：保持基线行为，由 `CoreRuntime::bootstrap` 第一步调用。
5. **窗口几何（`window_size.rs`）**：
   - 保留常量 `DEFAULT_WIDTH 1280`、`DEFAULT_HEIGHT 860`、`MIN_WIDTH 1120`、`MIN_HEIGHT 720`、`FOUR_COLUMN_CONTENT_WIDTH 800`、`CHROME_WIDTH 300`、`MAX_WORK_AREA_RATIO 0.9`、`SAVED_SIZE_KEY "window_size"` 与纯函数 `ui_zoom_factor`、`startup_width`、`parse_saved_size`、`format_saved_size`、`restored_size`；
   - 新增 `compute_startup_window_size(db: &Database, work_area: (f64, f64)) -> (f64, f64)` 与 `persist_window_size(db, logical_size, is_maximized, is_minimized)`（最大化/最小化时不写）。

## Acceptance Criteria

- [x] `z_log_tests.rs` 覆盖：行格式、`redact`、超单文件上限轮转且切片数不超上限、`prune` 天数/总量清理、`export_log_bundle` 产出 zip 且内容已脱敏、重复 init 不 panic。
- [x] `window_size` 基线单测通过，新增 `compute_startup_window_size` / `persist_window_size` 单测（含最大化不落盘、保存值超出工作区时被夹紧）。
- [x] `cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings` 通过。

## Comments

- Implemented standalone rolling logger in `crates/yezi-core/src/z_log.rs`:
  - Added `resolve_default_log_dir(identifier)` matching OS conventions (`%LOCALAPPDATA%\<id>\logs`, `~/Library/Logs/<id>`, `$XDG_DATA_HOME/<id>/logs` / `~/.local/share/<id>/logs`), falling back to `effective_identifier()` (`com.yezi.app.preview` on preview).
  - Added `init_standalone(log_dir: &Path) -> Result<LoggerGuard, LogInitError>` backed by `log` (`std` feature enabled in `crates/yezi-core/Cargo.toml`) using `config::get_project_config().logging`, `[YYYY-MM-DD HH:MM:SS][LVL][tag] body` formatting, `redact`, `domain_tag`, noisy target `Warn` filtering (`reqwest`, `hyper`, `h2`, `rustls`, `gpui`, `blade`, `wgpu`, `naga`, `cosmic_text`), `YEZI_LOG`/`RUST_LOG` override, stdout output in `debug_assertions`, atomic rotation `yezi.log -> yezi.log.1 .. .N`, and safe `Err(LogInitError::AlreadyInitialized)` on re-init.
  - Added `log_dir(&RuntimePaths) -> PathBuf` and updated `export_log_bundle(log_dir: &Path, dest: &Path) -> AppResult<PathBuf>` and `prune` to include rotated `yezi.log.<N>` slices while redacting bundle contents.
- Wired `install_panic_hook`, `init_standalone`, and `prune` into `CoreRuntime::bootstrap` step 1 in `crates/yezi-core/src/runtime.rs` (with `BootstrapOptions::init_logger` allowing test processes to skip duplicate global logger registration).
- Completed framework-independent geometry orchestration in `crates/yezi-core/src/window_size.rs` (`DEFAULT_HEIGHT = 860.0`, `pub const SAVED_SIZE_KEY`, `compute_startup_window_size`, `persist_window_size`).
- Added unit tests in `crates/yezi-core/src/z_log_tests.rs`, `crates/yezi-core/src/window_size.rs`, and `crates/yezi-core/src/runtime.rs`, and verified `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` (1019 passed, 0 failed, 3 ignored in `yezi-core`; 1 passed in `yezi-gpui`).
