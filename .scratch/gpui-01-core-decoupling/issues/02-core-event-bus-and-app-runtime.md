# Issue 02: `CoreRuntime` 启动编排与事件总线语义

Status: done
Blocked by: 01

## Summary

把 Issue 01 中的草稿启动序列正式化为 `CoreRuntime::bootstrap`，去除 4 个进程级静态通道（`GLOBAL_QUOTA_TX` / `GLOBAL_WATCH_TX` / `GLOBAL_AUTH_EXPIRED_TX` / `GLOBAL_AFFINITY_TX`），确立 `EventHub` 的滞后与快照重建语义，并按 `[app].channel` 与 `YEZI_DATA_DIR` 解析数据目录，使多个隔离运行时可在同一测试进程内并存。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/events.rs`、`crates/yezi-core/src/runtime.rs`、`crates/yezi-core/src/lib.rs`
  - `crates/yezi-core/src/config/**`、`config.toml`（新增 `[app]` 段：`identifier`、`channel`，纳入 `[compile_locks].locked`）
  - `crates/yezi-core/src/installer/**`（`DownloadRegistry::snapshot()`）
  - `crates/yezi-core/src/**` 中调用 `notify_*` / `GLOBAL_*_TX` 的位置（仅改为经 `EventHub` 发射）
- Do not modify:
  - `crates/yezi-core/src/z_log.rs`、`crates/yezi-core/src/window_size.rs`（Issue 04）
  - `crates/yezi-gpui/**`

## Implementation Details

1. **`EventHub` 语义（`events.rs`）**：
   - `CoreEvent` 10 变体（见 spec §2.2），载荷全部为强类型结构体；
   - `EventHub::new(capacity)`（默认 512）、`emit(&self, CoreEvent)`（无订阅者时静默丢弃）、`subscribe() -> broadcast::Receiver<CoreEvent>`；
   - 文档化滞后语义：收到 `RecvError::Lagged(n)` 的订阅者须调用 `CoreRuntime::resync_snapshot()`（返回 `RuntimeSnapshot { downloads: Vec<DownloadTask>, cached_updates, host_quotas, oauth_user }`）重建状态；
   - 测试辅助 `EventHub::collect_for(duration)` 或 `EventRecorder`（`cfg(test)` / `test-support` feature）。
2. **去静态通道**：
   - 删除 `GLOBAL_*_TX` 与 `OnceLock` 发送端；`notify_auth_expired()`、`notify_affinity_updated()`、配额与关注通知改为方法（`hub.emit(...)` 或持 `Arc<EventHub>` 的调用点注入）；
   - 401 处理：在 HTTP 层检测到 401 时由 `CoreRuntime` 后台任务执行 `oauth::revoke_oauth_session(.., RevokeReason::AuthExpired401)` 后发射 `CoreEvent::OAuthExpired`（保持基线顺序：先吊销、后通知）；
   - 配额事件：后台任务先 `db.update_host_rate_limit(...)` 落库、后发射 `CoreEvent::QuotaUpdated`。
3. **数据目录解析**：
   - `config.toml` 新增 `[app] identifier = "com.yezi.app"`、`channel = "preview"`（均 compile-locked）；
   - `resolve_app_data_dir(opts)` 优先级：`BootstrapOptions.data_dir` > `YEZI_DATA_DIR` > 平台目录（Windows `%APPDATA%`、macOS `~/Library/Application Support`、Linux `$XDG_DATA_HOME` 或 `~/.local/share`）+ 标识（`preview` 通道为 `<identifier>.preview`），回退规则沿用基线 `resolve_default_app_data_dir`；
   - 移除 `APP_DATA_DIR` 静态 `OnceLock`，`get_app_data_dir()` 调用点改为读 `AppState`/`CoreRuntime` 字段。
4. **`CoreRuntime::bootstrap(BootstrapOptions) -> Result<Arc<CoreRuntime>, BootstrapError>`**：
   - `BootstrapOptions { data_dir: Option<PathBuf>, log_dir: Option<PathBuf>, tokio: tokio::runtime::Handle, background_tasks: bool, register_protocol: bool }`；
   - 序列与基线 `lib.rs` setup 一致：代理 env 快照 → 打开 `yezi.db`（`strict_errors` 为真时返回错误而非 panic，由调用方决定退出）→ 缓存清扫（趋势榜、Star 快照、ETag/详情有界缓存、资产 LRU、图标 LRU）→ OAuth token 恢复 → `CatalogService::initialize_from_db` → `MirrorManager` 恢复 → 组装 `AppState` → 启动横幅日志 → 后台任务；
   - `background_tasks = true` 时启动：配额落库、401 吊销、启动静默清单同步（成功且有更新时置位 `startup_catalog_synced` 并发射 `CatalogSynced`）、限额探针 + 跨周期 GitHub 画像同步（成功发射 `AffinityUpdated`）；
   - `register_protocol` 默认由 `channel == "stable"` 决定（`preview` 不注册 `yezi://`，见路线图 §3.3）；
   - `CoreRuntime` 字段：`state: Arc<AppState>`、`events: Arc<EventHub>`、`paths: RuntimePaths { data_dir, log_dir, cache_dir }`、`channel`。

## Acceptance Criteria

- [x] `rg -n "GLOBAL_[A-Z_]+_TX|APP_DATA_DIR" crates/yezi-core/src` 无结果。
- [x] 单元测试：同一进程并行 bootstrap 两个临时目录运行时互不串扰；`EventHub` 10 类事件多订阅者接收；`Lagged` 后 `resync_snapshot()` 返回进行中与已终结下载任务；401 → 吊销 token → `OAuthExpired` 顺序；`preview` 通道数据目录带 `.preview` 后缀且不调用协议注册；`YEZI_DATA_DIR` 覆盖生效；外部 `config.toml` 覆写 `[app].channel` 被 `[compile_locks]` 拒绝。
- [x] `cargo test --workspace` 与 `cargo clippy --workspace --all-targets -- -D warnings` 通过。

## Comments

- Formalized `CoreRuntime::bootstrap(BootstrapOptions) -> Result<Arc<CoreRuntime>, BootstrapError>`, `RuntimePaths`, `RuntimeSnapshot`, and `CoreRuntime::resync_snapshot()` in `crates/yezi-core/src/runtime.rs`.
- Removed `GLOBAL_QUOTA_TX`, `GLOBAL_WATCH_TX`, `GLOBAL_AUTH_EXPIRED_TX`, `GLOBAL_AFFINITY_TX`, and `APP_DATA_DIR` `OnceLock` statics; routed all domain events through `EventHub` and per-runtime `RuntimeSignals` (with `tokio::task_local!` scoping for deep HTTP helpers and direct `AppState`/`CoreRuntime` methods), preserving 401 revoke-then-emit `OAuthExpired` and quota DB-persist-then-emit `QuotaUpdated` ordering.
- Added `[app]` (`identifier = "com.yezi.app"`, `channel = "preview"`) to `config.toml` and `[compile_locks].locked`, updated `config::schema` / `override_guard`, and implemented `resolve_app_data_dir` (`BootstrapOptions.data_dir` > `YEZI_DATA_DIR` > platform dir with `.preview` suffix for preview).
- Added `DownloadTask` and `DownloadRegistry::snapshot()` preserving both in-flight and terminal download tasks, plus `EventRecorder` and `EventHub::collect_for` test helpers in `crates/yezi-core/src/events.rs`.
