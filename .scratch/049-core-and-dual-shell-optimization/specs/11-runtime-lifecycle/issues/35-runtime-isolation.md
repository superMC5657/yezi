# Issue 35 · 按实例隔离可变状态与限流告警

Status: ready-for-agent
Blocked by: 31, 34

[S11 · 任务关停、实例隔离与缓存维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [31](../../10-http-requests/issues/31-http-client-registry-and-proxy-herd.md)（S10）、[34](34-task-tracker-and-concurrency-gates.md)。直接后续为 [41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）。

## 目标与复现输入

当前存在 25+ 进程级可变 `OnceLock`/`LazyLock` 全局状态（如 `PROCESS_GENERATIONS`、`ICON_CACHE_FLIGHTS`、`ICON_QUOTA_THROTTLE`、`KNOWN_DEFAULT_BRANCHES`、`readme_fetch` 6 个全局缓存与迫不得已的 `README_MEMO_TEST_LOCK`、`DYNAMIC_ASSET_CACHE`、`ASSET_FLIGHTS`、`DOFORCE_SHARED`、`PROCESS_DEFAULT_SIGNALS`、`WARNED` 等）：
1. 多个 `CoreRuntime`（或并行集成测试）互相污染图标世代、README 缓存、代理状态与限流记录；
2. `yezi-net/src/signals.rs:176-214` 的 `WARNED` 集合整个进程生命周期从不清空，导致速率配额耗尽/偏低日志每个 host 仅打印一次。

## 生产入口

- `crates/yezi-net/src/{context.rs,signals.rs,proxy/mod.rs,forge/mod.rs}`
- `crates/yezi-catalog/src/{context.rs,lib.rs,icons/{lanes.rs,cache.rs,probe.rs},github/{readme_fetch.rs,asset_fetch.rs,catalog_service/sources.rs},trends/service.rs}`
- `crates/yezi-core/src/{lib.rs,runtime.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-net/src/context.rs` 复用或补齐实例级 `NetContext`（由 `CoreRuntime` 创建并注入 `AppState`）：持有 `HttpClientRegistry`、`ProxyMonitor`、`RuntimeSignals`、`rate_limit_warned`（记录 `(host, reset_ts)`，当配额恢复高于阈值或 `now >= reset_ts` 时自动清除告警抑制）。
2. 在 `crates/yezi-catalog/src/context.rs` 复用或补齐实例级 `CatalogContext`（经 `CatalogHost::catalog_ctx(&self)` 暴露）：持有 `LaneGenerations`（替代 `PROCESS_GENERATIONS`）、`icon_flights`、`probe_flights`、`detail_flights`、`readme_memo`、`dynamic_asset_cache`、`asset_flights`、`doforce_shared`、`known_default_branches`、`quota_throttles` 与并发 `Semaphore`。
3. 按实例污染测试迁移可变状态。先覆盖凭据、限流、世代和缓存，复用 31–34 已有实例对象。其余仅列清单并说明生命周期，允许只读常量与必要 OS 单例。
4. 补写双 `CoreRuntime` 并行隔离回归测试：同一测试进程内并发创建两个独立 `CoreRuntime`（独立临时目录与 DB），验证推进一个实例的 `IconLane` 世代、写入 README/趋势缓存、触发 401/限流告警均完全不影响另一个实例。

## 实施验收清单

- [ ] 按实测列出已迁移与保留状态，两个实例间无凭据、限流、请求、世代与缓存污染。
- [ ] 新增 `signals` 限流告警单测：同一 host 在 `reset` 时间过去或配额恢复后再次跌破阈值能够重新输出告警日志。
- [ ] 双 `CoreRuntime` 并行隔离回归测试通过（无需串行锁即可并发跑全量测试）。
- [ ] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib` 全绿。

## 边界与交付

保持 `config/yezi.toml` 的编译期与启动期加载语义不变，不破坏 `test-isolated-config` 测试夹具。

## Comments
