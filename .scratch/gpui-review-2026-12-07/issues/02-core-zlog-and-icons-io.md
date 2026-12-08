# Issue 02: Core `z_log` Robustness & Async Icon I/O Pipeline

Status: resolved
Batch: Batch 1 (`yezi-core`；与 `01` 共用 `runtime.rs`，建议 `01 → 02` 顺序执行)
Severity: High (S-24, S-25, S-32, G1-a3, G1-c4, G1-c5, G1-c8)
Exclusive Files:
- `crates/yezi-core/src/z_log.rs`
- `crates/yezi-core/src/runtime.rs`（仅调整 `z_log::prune` 与 `init_standalone` 的调用顺序）
- `crates/yezi-core/src/icons/service.rs`
- `crates/yezi-core/src/icons/confirmed.rs`
- `crates/yezi-core/src/services/catalog_detail.rs`（同步 `get_confirmed_icons_batch` 返回语义）
- `crates/yezi-core/src/services/facades.rs`（同步 `get_confirmed_icons_batch` 门面签名）
- `crates/yezi-core/src/icons/lanes.rs`

## Findings

1. **`CoreRuntime::bootstrap` 在 `init_standalone` 之后执行 `z_log::prune`，可删掉已打开的过期 `yezi.log`**（G1-c4）
   - `crates/yezi-core/src/runtime.rs:261-270` & `z_log.rs:869-915`：超过 14 天未启动时，Unix 会删除已打开文件致全会话写入孤儿 inode，Windows 因共享锁删除失败。
2. **`z_log` 轮转失败将永久停写日志或截断未归档日志**（G1-c5）
   - `crates/yezi-core/src/z_log.rs:95-143, 193-205`：忽略 `rename` 失败后直接 `truncate(true)`，且重开失败后 `inner.file` 永久保持 `None` 永不重试。
3. **`z_log` 行为偏离 `docs/logging.md` §2・§6 & 非规范目标映射**（S-24, S-25, G1-c8）
   - `z_log.rs:342`：`stdout_in_debug` 传 `cfg!(debug_assertions)`，release 下设置 `YEZI_LOG=debug` 不写 `Stdout`。
   - `z_log.rs:856-858`：`is_log_file_path` 匹配任意 `*.bak`（如 `yezi.db.bak`、`config.toml.bak`），违背「仅清理 `*.log` / `*.log.bak`」。
   - `z_log.rs:977-980`：导出 zip 内 `README.txt` 硬编码编译期常量 `KEEP_DAYS`/`MAX_TOTAL_BYTES`，忽略运行期 `config.toml [logging]` 覆写。
   - `z_log.rs:383-458`：缺少 `"self_update"` / `self_update::*` 等规范目标映射，且残留废弃 Tauri 目标 `"webview"` / `"yezi_lib::"` / `"commands::*"`（注：`docs/logging.md` §3 规范标签不包含 `"i18n"`/`"yezi"`/`"single_instance"`，前端调用方在 `05`/`06`/`12` 统一改用 `"app"` / `"ui"`，`z_log.rs` 可按需兜底映射）。
4. **`icons/service.rs` 在 Tokio worker 线程且持有 DB 锁期间同步写盘，并遗漏 `state.scope(...)`**（S-32）
   - `crates/yezi-core/src/icons/service.rs:475-496, 502, 618-624, 681, 748, 766`：持有 `state.db()` 锁时调用同步 `write_icon_file`，且两处异步函数缺 `state.scope(...)`。
5. **`get_confirmed_icons_batch` 混返本地磁盘路径与 `https://` URL，以及 `IconLane` 进程全局静态**（G1-a3, G1-c8）
   - `crates/yezi-core/src/icons/confirmed.rs:107-143` 同一 `String` 混返路径与 URL，易引发前端路径/URL 误判；`icons/lanes.rs:14-17` 世代计数器为进程全局静态。

## Acceptance Criteria

- [x] `CoreRuntime::bootstrap` 在 `z_log::init_standalone` **之前**执行 `z_log::prune`。
- [x] `z_log` 轮转时仅在备份成功或明确安全策略下截断当前日志；重开失败时保留后续写日志重试机会。
- [x] `z_log` 按 `docs/logging.md` 修正：`YEZI_LOG` 在 release 亦可写 `Stdout`、`is_log_file_path` 仅匹配 `*.log` / `*.log.bak`、导出 `README.txt` 使用运行期 `[logging]` 配置、补齐 `self_update::*` 等目标映射并移除已废弃 Tauri 目标。
- [x] `icons/service.rs` 释放 DB 锁后通过 `tokio::task::spawn_blocking` 执行磁盘写入，并为异步入口补齐 `state.scope(...)`。
- [x] `get_confirmed_icons_batch` 明确区分或规范化本地路径与远端 URL 语义（或按约定拆字段/显式枚举并同步更新调用方）；`IconLane` 世代计数器随 `AppState` 实例隔离（或确保多实例单测互不干扰）。
- [x] `cargo test -p yezi-core` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 agent: `runtime.rs` 将 `z_log::prune` 移至 `init_standalone` 之前。`z_log` 轮转仅在归档 rename 成功时截断，失败则续写原文件；新增 `ensure_file_locked` 在句柄缺失时重开；`YEZI_LOG=debug` 在 release 也写 Stdout；`is_log_file_path` 仅匹配 `*.log`/`*.log.bak`/`*.log.<N>`；导出 README 使用运行期 `[logging]`；补 `self_update::*` 映射，移除 `webview`/`yezi_lib::`/`commands::*`，`i18n`/`yezi`/`single_instance` 兜底归 `app`。
- `icons/service.rs` 下载落盘统一走 `cache_icon_url_shared_hit`（阻塞线程池写盘、DB 锁只覆盖元数据）；`cycle_app_icon`/`restore_or_fetch_icon_cycle` 包装 `state.scope(...)`。
- `get_confirmed_icons_batch` 返回 `ConfirmedIcon::{LocalPath, RemoteUrl}`（定义于 `catalog_detail.rs`，门面同步）；`icons/confirmed.rs` 无需改动。`IconLane` 世代收敛为可独立构造的 `LaneGenerations`（进程默认实例 + 测试实例隔离）。
- 因移除废弃目标，同步更新 `z_log.rs` 的 `#[path]` 测试模块 `z_log_tests.rs`，并新增轮转失败/重开/`.bak` 范围/README 配置单测。
- 实测：`cargo fmt --all -- --check` 通过；`cargo test -p yezi-core` 1049 passed / 0 failed；`cargo clippy --workspace --all-targets -- -D warnings` 通过。
