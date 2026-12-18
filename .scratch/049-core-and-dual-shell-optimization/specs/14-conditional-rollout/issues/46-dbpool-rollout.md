# Issue 46 · 数据库连接池与后台调用迁移

Status: needs-triage
Blocked by: 29, 36, 37, 40, 41, 43, 45
Gate: DbPool: adopt

[S14 · 按实测启用的核心重构](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands) · [启用条件](../../../executor.md#gates)

条件实施工单。直接前置为 [29](../../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）、[36](../../11-runtime-lifecycle/issues/36-quota-consistency.md)（S11）、[37](../../11-runtime-lifecycle/issues/37-periodic-cache-maintenance.md)（S11）、[40](../../12-assets-and-caches/issues/40-core-icon-tone-persistence.md)（S12）、[41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）、[43](../../13-installer-reliability/issues/43-installer-async-blocking-offload.md)（S13）、[45](../../13-installer-reliability/issues/45-structured-net-and-app-errors.md)（S13）。没有直接后续。

仅在评估记录明确为 `DbPool: adopt` 且基线仍适用时启动。复测失效则保留现有实现，记录证据并退回 `needs-triage`。

## 目标与复现输入

基线 `AppState.db`、`CatalogHost::db_handle()`、`InstallerHost::db()`/`history_db()` 直接暴露 `Arc<Mutex<Database>>`；`detail_service.rs`、`card_hydrator.rs`、`trends/service.rs`、`launchpad/*`、`installer/engine.rs` 与 `runtime.rs` 配额协程均在 Tokio Worker 上同步抢锁写库。配额路径按 36 的现状核对。

## 生产入口

- `crates/yezi-db/src/{pool.rs,lib.rs,apps.rs,error.rs}`、两壳测试夹具和 `architecture_guards.rs`
- `crates/yezi-core/src/{lib.rs:30-165,runtime.rs:265-535,services/*.rs,userdata/mod.rs}`
- `crates/yezi-catalog/src/{lib.rs:36-125,repositories/*,icons/*,trends/*,launchpad/*,recommend/*,oauth/*,github/*}`
- `crates/yezi-desktop/src/installer/{mod.rs:67-160,engine.rs,uninstall.rs,download.rs,startup.rs,managed.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 原型转生产的约束

以下为 1 写加多读的候选实现。以 29 实测胜出的最小方案为准。若仅串行后台执行有效，则保留主线实现，不触发本票。

1. 在 `crates/yezi-db/src/pool.rs` 实现纯 `std` 的 `DbPool`（`#[derive(Clone)]` 包装 `Arc<DbPoolInner>`）与 `DbFuture<T>`：
   - **文件模式 `DbPool::open(path, reader_count)`**（按 29 的测量选择读线程数）：
     - 启动 1 个专用 OS 线程 `yezi-db-writer`，独占唯一 RW `Database`（`WAL`、`synchronous = NORMAL`、`foreign_keys = ON`、`durable()` 100% 线程独占），消费有界写任务队列（如容量 512）；
     - 启动 `reader_count` 个专用 OS 线程 `yezi-db-reader-{i}`，每线程持 1 条持久化只读连接（`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` + `PRAGMA query_only = ON` + `busy_timeout = 5000` + `cache_size = -16000` + `temp_store = MEMORY` + 256 语句缓存），共享 `Mutex<VecDeque<ReadJob>> + Condvar` 有界队列。
   - **内存模式 `DbPool::open_in_memory()`**（单测与内存降级兜底）：启动单 Actor 线程，`read`/`write` 均路由至同一内存 `Database`。
   - **异步原语 `DbFuture<T>`**：仅用 `std::future::Future` + `std::task::Waker` + `Arc<Mutex<Slot<T>>>` 实现，无需任何外部异步运行时即可在 Tokio 或 GPUI executor 中 `.await`。对未开始执行的读任务支持 `Drop` 时置 `cancelled: AtomicBool` 跳过执行；写任务入队后执行完毕保持久化语义。
   - **双形态 API**：`read(f) -> DbFuture<T>`、`write(f) -> DbFuture<T>`、`read_blocking(f) -> AppResult<T>`、`write_blocking(f) -> AppResult<T>`、`shutdown(&self)`（`Drop` 亦排空队列并 join 工作线程）。
2. 在 Writer/Reader 线程中以 `std::panic::catch_unwind` 包裹任务闭包，捕获 panic 映射为 45 定义的 `AppError::DatabaseInternal`，绝不杀死工作线程或毒化连接池。
3. 导出 `DbPool` 与 `DbFuture` 并在 `yezi-db` 内编写完备并发单测。

- [ ] `crates/yezi-db/Cargo.toml` 保持零 `tokio`/`reqwest`/`yezi-net` 依赖，`architecture_guards` 全部通过。
- [ ] 文件模式并发压测：写线程执行 100ms 模拟慢写事务期间，4 个并发 `db.read(...).await` 可在 <30ms 内并行完成（只作基准参考，正确性以同步屏障证明读写重叠）。
- [ ] `open_in_memory()` 读写一致性、`DbFuture` Drop 取消未开始读任务、闭包 panic 恢复不杀死线程、`shutdown()` 排空挂起写入全部有单测验证。
- [ ] `cargo test --locked -p yezi-db --lib` 全绿。

## 实施范围

1. 替换宿主 Trait 与核心状态：
   - `CatalogHost` 移除 `db_handle()` 与 `db() -> Result<MutexGuard, String>`，统一暴露 `fn db(&self) -> &DbPool;`；
   - `InstallerHost` 移除冗余 `db()` 与 `history_db()`，统一暴露 `fn db(&self) -> &DbPool;`；
   - `AppState.db` 改为 `DbPool`，移除 `AppState::db() -> Result<MutexGuard, String>`。
2. 全仓异步调用链迁入 `db.read(...).await` / `db.write(...).await`：
   - 覆盖 `yezi-catalog` 全部异步仓储与服务、`yezi-desktop` 异步安装/卸载/下载路径、`yezi-core/src/services/*` 与 `resync_snapshot().await`；
   - 仅在非 UI 线程的 `CoreRuntime::bootstrap` 引导阶段与 `installer::run_blocking` 内部同步代码使用 `db.read_blocking(...)` / `db.write_blocking(...)`。
3. 适配 36 的配额写入通道，不改变广播与落盘顺序。
4. 同步适配 `401` 吊销协程、所有测试夹具（`TestCatalogHost`、`TestInstallerHost`、`AppState::test_with`）与 `installer_e2e_tests`。

先按 29 通过的最小模型构建并测试池，再迁移。保留 01、12 的异步门面，移除已无用的阻塞包装。删除旧入口前同步迁移后台任务、启动、窗口、安装器和两壳全部测试夹具。库存相关操作路由到同一权威连接或采用经验证的版本化快照。36 的批写与 34 关停规则不变。

## 实施验收清单

- [ ] 正式迁移后增加守卫，禁止生产路径绕过池直接 `Mutex<Database>` 或 GPUI 调用阻塞入口。
- [ ] `detail_service.rs`、`card_hydrator.rs`、`trends/service.rs`、`launchpad/*`、`recommend/sync.rs`、`installer/engine.rs` 的异步路径全部经 `DbPool::read/write().await` 执行，零同步阻塞 Tokio Worker。
- [ ] 36 的配额时序与退出测试在新后端通过。
- [ ] `cargo test --locked --workspace --no-fail-fast` 全绿。
- [ ] 在文件库跑 29 所有跨连接用例和 36 回归。队列满不阻塞 UI，panic 后清理事务，关停不自等待。复测端到端收益，达不到阈值恢复原实现。

## 边界与交付

维持 12–14 已验收的主线程与事务约束。

## Comments

- 29（`83275eda`）的最终判断是 **DbPool: keep**；读写混合基准未达门槛。本票保持条件未触发，没有替换生产连接。
