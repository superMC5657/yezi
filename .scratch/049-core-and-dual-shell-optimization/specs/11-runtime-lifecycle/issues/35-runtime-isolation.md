# Issue 35 · 按实例隔离可变状态与限流告警

Status: resolved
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

- [x] 按实测列出已迁移与保留状态，两个实例间无凭据、限流、请求、世代与缓存污染。
- [x] 新增 `signals` 限流告警单测：同一 host 在 `reset` 时间过去或配额恢复后再次跌破阈值能够重新输出告警日志。
- [x] 双 `CoreRuntime` 并行隔离回归测试通过（无需串行锁即可并发跑全量测试）。
- [x] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib` 全绿。

## 边界与交付

保持 `config/yezi.toml` 的编译期与启动期加载语义不变，不破坏 `test-isolated-config` 测试夹具。

## Comments

### 实例所有权

- NetContext 归所属 CoreRuntime，持有既有 HTTP 池、自己的代理快照/刷新合并/调度器以及限流、OAuth 去重。显式实例优先于任务局部作用域，删除进程的“最近 CoreRuntime”指针；无 Core 所属的独立传输池不得接触任一 Core 的信号和凭据。代理工作接入 34 的原任务托管，保持启动 env 优先和单实例失败重探合并。
- CatalogContext 归所属实例；保留 34 的真实补图 lane/取消/信号限额和 33 的在途表与趋势缓存，不再建立重复表。迁入 README 的分支、目录树、变体备忘与有效期、图标默认分支、动态文件配额、图标/资产节流和待删文件。OAuth 吊销必须取得对应的明确目录对象；删共享 README 测试锁。保留启动期只读配置、环境输入、正则/Forge 对象、OS 入口和不承载业务状态的唯一序号。
- 告警按规范 host 与 reset 窗口追踪低阈/耗尽，健康回升或跨窗后可重新发，迟到旧窗口与同一已过期 reset 的重复回包不会反复触发。额度投递、接受权威和批量写盘留给 36。

### 实测记录

- 冻结基线 76ea970c1924a9904cb2606a37314a5435f6bd9c，云 Linux x86_64。此前独立隔离验收三轮均通过（其中两轮并发）：显式实例读到各自配额 1/9，图标世代和缓存文件分离，会话过期不改变另一个运行时的状态，另一个运行时的 README 正常写入。该记录只保留结果，不纳入独立网络验收工具或原始请求数据。
- 正常 Core 单测 `runtime::tests::parallel_bootstraps_in_same_process_are_completely_isolated` 在同一进程并行启动两个真实 CoreRuntime，各有文件 SQLite、缓存及事件总线，不依赖全局串行锁。用内存的本地会话世代、非敏感限额元数据及公开数据，验证两个活动作用域、双 lane、401 与配额事件的归属；退出后重开两个数据库，分别核对同键但不同内容的 README、趋势快照及配额 1/9。无网络端点、凭据或代理。
- `clearing_one_catalog_memo_preserves_the_other_catalogs_public_entry` 直接覆盖同一公开 README 键跨 Catalog 实例的隔离；`quota_warning_rearms_on_health_or_reset_only_in_its_runtime` 用受控时间覆盖 host 归一化、告警低转耗尽、恢复、跨窗、缺 reset 和迟到旧窗口。
- 此前 Rust 默认并发门（`cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-core --lib`）Catalog 464、Core 226（11 个原有 ignore）、Net 145，共 835 过、0 失败、0 额外过滤。最终生产差异仅 Net 增加“缺省 reset 也使用已记窗口”，Net 随后全包 145/145。
- 收窄仅改测试与报告，重跑 `cargo fmt --all --check`。在同一冻结源以 `cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-core --lib --no-run --message-format=json` 实际重编并固定三包 ELF；上述三个确切用例分别通过，其中 Core 0.32 秒。最终 Net 无过滤 145/145（两次）。云环境重连接中断了收窄快照 Core/Catalog 的无过滤复测，未取得二者完整退出码；不将早期生产门或单项替代该次结果。未验收原生 Windows/macOS 或真实桌面画面。

- 最终纯源 `ee0d6c28`：对固定的最终测试二进制单独完整复验，Catalog **465/465**、Core **226 通过，11 既有忽略**，均 0 失败、0 过滤，Net 同版 **145/145**。三库合计 **836 通过，0 失败**。采用各自 crate 工作目录和独立可写测试目录；最终双实例、公开 README 隔离和告警窗口正向单测亦分别通过。两壳与 36 的联合工作区复验另外记录。
