# Issue 34 · `CoreRuntime` 任务托管、`shutdown()` 与全局并发闸门

Status: ready-for-agent
Blocked by: 07, 12, 33

[S11 · 任务关停、实例隔离与缓存维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [07](../../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[33](../../10-http-requests/issues/33-generic-singleflight-adoption.md)（S10）。直接后续为 [35](35-runtime-isolation.md)、[36](36-quota-consistency.md)、[37](37-periodic-cache-maintenance.md)。

## 目标与复现输入

1. `icons/lanes.rs:293-299`（`spawn_icon_fetch_lane`）、`icons/cache.rs:678-695`（`spawn_cache_selected_icon`，且漏传 `RuntimeSignals`）、`recommend/sync.rs:63-74`（`spawn_github_affinity_sync`）、LRU 盘扫任务与 `runtime.rs` 后台协程均为 fire-and-forget 游离任务，既无 `JoinHandle` 也无法在关停或世代切换时中止在途请求；
2. 每次 `spawn_icon_fetch_lane` 自带独立 `buffer_unordered(5)`，快速搜索/切页会叠加多代 `generations * 5 * 3` 并发请求；`spawn_cache_selected_icon` 与跨详情 `checksum` 拉取均无全局并发上限；LRU 盘扫无并发防重入守卫。

## 生产入口

- `Cargo.toml`、`crates/yezi-core/Cargo.toml`、`crates/yezi-catalog/Cargo.toml`
- `crates/yezi-core/src/{lib.rs,runtime.rs:175-186,390-510}`
- `crates/yezi-catalog/src/{lib.rs,icons/{lanes.rs,fetch.rs,cache.rs,probe.rs},github/detail_fetch/checksum.rs,recommend/sync.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在根 `Cargo.toml` `[workspace.dependencies]` 声明已在 `Cargo.lock` 的 `tokio-util = { version = "0.7", features = ["rt"] }`。
2. 在 `CoreRuntime` / `AppState`（经 `CatalogHost` 暴露）引入：
   - `tasks: TaskTracker` + `cancel: CancellationToken`；
   - `spawn_managed(fut)` 统一自动包裹 `signals.scope(...)` 与 `cancel.child_token()`；
   - `pub async fn shutdown(&self)`：触发 `cancel.cancel()`、`tasks.close()`、限时等待 `tasks.wait()` 排空，确认重要写入完成后再释放数据库资源。
3. 改造所有游离后台任务全部经 `spawn_managed` 派生：
   - `IconLane` 每次 `advance()` 时取消上一世代的 `child_token`（真正中止在途 HTTP 探测/下载，而非仅等下一循环检查 `should_stop`）；
   - `spawn_cache_selected_icon`、`spawn_github_affinity_sync` 与 LRU 盘扫全部纳入托管并继承 `RuntimeSignals::scope`。
4. 引入实例级共享并发闸门：
   - `icon_probe_semaphore`（全局上限如 8）覆盖全部通道与 `spawn_cache_selected_icon`；
   - `checksum_fetch_semaphore`（全局上限如 6）覆盖并发详情校验和拉取；
   - `lru_prune_in_flight: AtomicBool` 防止同一目录并发执行多次全盘 LRU 扫描。

接管 07 的同一维护任务。区分视图取消、共享请求和必须完成的业务写入，不能在关停时直接丢弃已确认的安装、设置与配额写入。

## 实施验收清单

- [ ] 生产源码中 `yezi-catalog` 与 `yezi-core` 零未托管的游离 `tokio::spawn`（全部纳入 `TaskTracker` 或明确的请求作用域任务）。
- [ ] 新增世代取消单测：在慢 HTTP 桩上连续触发 3 次 `spawn_icon_fetch_lane`，前两代在途请求被立即取消，同时峰值并发请求数严格不超过 `icon_probe_semaphore` 上限。
- [ ] 新增 `CoreRuntime::shutdown()` 单测：在途后台同步与图标任务在关停后迅速退出且 `tasks.is_empty()` 与 必要写入可在重启后读回。
- [ ] `cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib` 全绿。

## 边界与交付

同步在 Tauri 与 GPUI 退出钩子接入优雅关停（若退出时间受限设合理排空上限如 2s，不卡死进程退出）。

## Comments
