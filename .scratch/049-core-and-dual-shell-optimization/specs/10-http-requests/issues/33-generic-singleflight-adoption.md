# Issue 33 · 通用 `Flights<K, V>` Singleflight 全链路接入

Status: ready-for-agent
Blocked by: 24, 32

[S10 · HTTP 连接池、重试与请求合并](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [24](../../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）、[32](32-unified-http-executor.md)。直接后续为 [34](../../11-runtime-lifecycle/issues/34-task-tracker-and-concurrency-gates.md)（S11）、[41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）。

## 目标与复现输入

1. `detail_service::resolve_app_detail` 无 Singleflight，并发打开同一应用触发多份完整扇出并在 CAS 冲突时整链路重试；
2. `fetch_readme_variants`、`fetch_developer_profile_with_cache`、`search_github_online`、`launchpad/feed::load_feed`、`recommend::sync_github_affinity_signals`、`icons/probe`（跨通道探测）、`trends` 非 doforce 4 榜（Daily/Weekly/Monthly/New）均无请求合并；
3. `trends/service.rs:51,318-335,392-447` 手写重复 `DOFORCE_INFLIGHT`，且 `InflightCleanup::drop` 在锁冲突时调用 `tokio::spawn`，在运行时外或关停期间析构会直接 **panic**。

## 生产入口

- `crates/yezi-net/src/singleflight.rs`（新增）
- `crates/yezi-catalog/src/icons/singleflight.rs`（合并迁移）
- `crates/yezi-catalog/src/{repositories/detail_service.rs,github/{readme_fetch.rs,developer_profile.rs},trends/service.rs,icons/probe.rs,launchpad/feed.rs,recommend/sync.rs}`
- `crates/yezi-core/src/services/catalog_sync.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-net/src/singleflight.rs` 实现泛型 `Flights<K, V>`（基于同步短锁 `std::sync::Mutex<HashMap<K, watch::Receiver<...>>>` + RAII 清理守卫，清理仅执行 O(1) 同步 `HashMap::remove`，**零 `Drop` 内 `tokio::spawn`**，支持领跑者被取消时通知等待者或自动重跑）。
2. 迁移 `icons/singleflight.rs` 与 `trends/service.rs::DOFORCE_INFLIGHT` 全部改用 `yezi_net::Flights`，彻底删除 `InflightCleanup::drop` 的 `tokio::spawn`。
3. 接入 `Flights` 覆盖：
   - `detail_service::resolve_app_detail` / `revalidated`（键 `(canonical_id, revalidate_mode)`）；
   - `trends::service` 全部 6 类榜单；
   - `github::readme_fetch::fetch_readme_variants` 与 `developer_profile`；
   - `icons::probe` 按 `(owner, repo)` 合并跨通道并发探测；
   - `recommend::sync_github_affinity_signals` 防并发重复 50 页分页拉取；
   - `launchpad::feed::load_feed` 与 `catalog_sync`（同参并发同步共享在途结果）。

24 的视图取消只解除自身等待。请求键隔离实例、会话、资源及强刷语义，取消领跑者不得使其他订阅者丢失结果。

## 实施验收清单

- [ ] `Flights<K, V>` 单元测试覆盖：10 路并发仅执行 1 次 loader、loader 失败所有等待者收到错误、领跑者中途被 drop/cancel 不 panic 且不卡死等待者、在 Tokio 运行时外部 drop 清理守卫不 panic。
- [ ] 本地 HTTP 计数单测证明并发 5 次 `resolve_app_detail("owner/repo")` 与并发 5 次 `get_trend_board(Daily)` 各仅发出 1 轮上游 HTTP 请求。
- [ ] 全仓删除手写 `DOFORCE_INFLIGHT` 与 `InflightCleanup::drop` 内 `tokio::spawn`。
- [ ] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib` 全绿。
- [ ] 验证首个视图销毁、末个等待者退出、登出后旧响应返回以及不同账号同键并发。

## 边界与交付

强制刷新与非强制刷新按不同 key 隔离，避免缓存命中读误复用或污染强制刷新语义。

## Comments
