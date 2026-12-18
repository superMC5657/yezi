# Issue 33 · 通用 `Flights<K, V>` Singleflight 全链路接入

Status: resolved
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

- [x] `Flights<K, V>` 单元测试覆盖：10 路并发仅执行 1 次 loader、loader 失败所有等待者收到错误、领跑者中途被 drop/cancel 不 panic 且不卡死等待者、在 Tokio 运行时外部 drop 清理守卫不 panic。
- [x] 本地 HTTP 计数单测证明并发 5 次 `resolve_app_detail("owner/repo")` 与并发 5 次 `get_trend_board(Daily)` 各仅发出 1 轮上游 HTTP 请求。
- [x] 全仓删除手写 `DOFORCE_INFLIGHT` 与 `InflightCleanup::drop` 内 `tokio::spawn`。
- [x] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib` 全绿。
- [x] 验证首个视图销毁、末个等待者退出、登出后旧响应返回以及不同账号同键并发。

## 边界与交付

强制刷新与非强制刷新按不同 key 隔离，避免缓存命中读误复用或污染强制刷新语义。

## Comments

### 实施机制

- Net 每个调用持独立 RAII 参与守卫，短同步锁只登记和按指针摘键。共享表用 watch 发布成功或业务错误，领头者持有的许可可由仍等待的调用接手；运行中的 loader 不分离为后台任务。只剩末个调用时，取消即丢弃请求，不需要在 Drop 中访问 Tokio。错误仍按原分类传递。
- 实际入口已接入：详情三种读取模式；README 及开发者资料、GitHub 关键词、六个趋势榜、跨通道图标探测和缓存下载、画像分页、Launchpad、目录清单同步。Healthy 与 Rising 共用原始数据，保留各自排序；清单不同模式保留原写入串行化及来源 CAS。图片位置、包安装、镜像选择及 HTTP 执行器的超时与重试不由单飞改变。
- 独立实例不共享表。键按行为包括规范资源、实例、实际凭据及会话世代、强刷、源/目录修订和其他真正请求维度；不记录凭据或指纹，也不持久化单飞键。旧身份的成功在业务写锁内失权，旧身份的 401 不撤销新会话；同 token 重登的后续请求也保留其原世代。公开 New 趋势缓存排除私有仓库，不回读旧的混合缓存。

### 复现与证据

- Linux x86_64 云端，Rust 1.100.1。基线为 30285a8028b41a62e50a69d88fe42f0ae59413f8（tree 347f26c1b5db68a22bd2824ee8666520eeb0ba29）。最终生产源清单 SHA-256：fc40f00964a396530a70a683793c560500a6635368ed2afe42459a587c87d0eb。真实回环验收另在冻结生产源上增加三个 test-only 挂载文件，[可直接重放](../evidence/33/README.md)，不放宽生产 TLS、不安装系统根证书。
- 基线对照按三轮预定输入复验；候选每轮分别先跑独立一条冷详情，再启动五个正在等待的视图。两个场景计的是本机服务器收到的真实请求，不从次数推算延迟改善。

| 真实入口 | 五路并发的基线（每轮） | 五路并发的候选（每轮） |
| --- | --- | --- |
| 详情 acme/tool | 三个业务 GET 与两个 CDN HEAD，每路径 5 次，共 25 次（单条冷调用每路径 1 次） | 三个业务 GET（repo / README / release）和两个 CDN HEAD（acme / tool），每路径 1 次，共 5 次，与单条冷调用完全一致 |
| Daily | HTTPS 回环 GET 5 次 | HTTPS 回环 GET 1 次，5 份响应相同 |

- 附加黑盒：先入请求取消后服务端看到 TCP EOF，仍附着的调用接手，恰好再发生 1 次 release 请求；末个调用取消也在放响应门前观察到 EOF，SQLite 没有写入详情，新请求能完成。两个独立实例的同键不相互等待。A 被放行的迟到 200、迟到 401、相同 token 重登均不能替换 B 的 SQLite 详情、README 和 release ETag；旧 401 不进入吊销通道，当前 B 的真实 401 仍通知当前世代。普通读取与强刷能各自进行，晚回的普通读取不覆盖强刷结果；实际目录清单五路同参强刷共用一波，下一次强刷另起请求。
- 最终完整命令 cargo test --locked --offline -p yezi-core -p yezi-catalog -p yezi-net --lib：Core 224 过（11 个原有 ignore）、Catalog 459 过，Net 143 过，共 826 通过、0 失败、0 额外过滤。cargo fmt --all --check 通过；原手写 DOFORCE_INFLIGHT 与 InflightCleanup 已删除。验收未运行原生 Windows/macOS 或客户端画面，不将定向回环声称为整个工作区或外网验收。
- 真回环 ELF SHA-256：基线 1cb7f82a32643799425146fd7082c8918f84608cf9de1fab61042b178ea52dec；候选 59daff631b051d3b66afc4a9b34e74756722a416074c59186470eeb7177ccf81。取消/隔离服务器明细 SHA-256：fe44e970487d4920b20ad5ba618b6d75404866439cd12e6d1a024385d4ac3daf。
- 实现与关联验证提交：`4f3349f9`。
