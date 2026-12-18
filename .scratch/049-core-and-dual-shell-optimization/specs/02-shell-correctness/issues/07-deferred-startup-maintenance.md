# Issue 07 · 冷启动维护任务异步延迟化

Status: resolved
Blocked by: 01

[S02 · 交互对齐、短超时与启动维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）。直接后续为 [34](../../11-runtime-lifecycle/issues/34-task-tracker-and-concurrency-gates.md)（S11）、[37](../../11-runtime-lifecycle/issues/37-periodic-cache-maintenance.md)（S11）。

## 目标与复现输入

`crates/yezi-core/src/runtime.rs:281-293` 在 `CoreRuntime::bootstrap` 同步阶段依次执行 `prune_expired_trend_board_cache`、`prune_starred_feed_cache`、`prune_bounded_caches`、`enforce_asset_quota_lru`、`purge_dynamic_asset_dir_in_cache_dir` 与 `enforce_icon_quota_lru`（扫描整个 `icons/` 与 `assets/` 目录），直接拖慢应用冷启动首帧渲染时间。

## 生产入口

- `crates/yezi-core/src/runtime.rs:280-294,435-496`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 从 `CoreRuntime::bootstrap` 的同步主路径中抽离 `run_startup_cache_maintenance(db, data_dir, cache_dir)`。
2. 当 `opts.background_tasks == true` 时，将其作为延迟异步任务在 Tokio 运行时启动（延迟 3s 后通过 `spawn_blocking` 执行，并接入 `tokio::select!` 监听 `shutdown_rx` 提前退出）。
3. 当 `opts.background_tasks == false`（单测与隔离夹具）时不触发后台维护，保留显式可调函数供单测直接覆盖维护逻辑本身。

## 实施验收清单

- [x] `CoreRuntime::bootstrap` 同步路径不再扫描 `icons/` 或 `assets/` 目录，也不执行过期缓存全表裁剪。
- [x] 新增回归测试：在 `background_tasks = true` 且缩短延迟（或显式 helper）下确认维护任务执行并响应 `CoreRuntime` Drop 提前取消；在 `background_tasks = false` 时 `bootstrap` 返回前不改动目录缓存文件。
- [x] `cargo test --locked -p yezi-core --lib -- runtime` 全绿。

## 边界与交付

仅调整执行时机，不改变各裁剪函数本身的淘汰规则（长会话周期与无界表补齐留给 37）。

## Comments

- Linux 云端，基线 `7551b2b2`：旧测试 `bootstrap_purges_leftover_dynamic_asset_dir` 1/1 复现禁用后台时仍同步删除遗留动态文件。两壳各调用一次同一 Core 引导入口；新实现只有 Core 在启用后台任务时登记一轮延迟维护。用暂停时钟验证到 2.999 秒时真实缓存文件和 SQLite 过期行未删除，3 秒后阻塞池实际删除过期数据并保留仍有效数据；禁用后台时目录和 SQLite 均保留。Core Drop 唤醒尚在等待的任务，阻塞池真正开始执行前也检查关停；已开始的同步维护不会被强行中断。
- 单线程 Tokio 测试持住注入的慢维护任务时，另一异步任务同时完成，且维护的线程 ID 与异步执行器不同。静态资源和图标目录扫描/裁剪均无 SQLite 互斥锁；所用的配额、保留期和淘汰次序不变。延迟后的动态徽章清理只移除启动前遗留文件，串行化本进程动态写盘与发布，避免擦除首屏下载或已被 UI 引用的徽章。实际 loopback 徽章桩测试中，带旧文件时间的活跃徽章保留、遗留文件清除，第二次读取上游请求累计仍为 1。
- 冻结生产测试树 `728c56cf62719dfda9cb1db335f87886473093cd`（不含并行 02/05 修改）：`cargo test --locked -p yezi-core --lib -- runtime` 21 通过、0 失败、1 原有忽略、200 名称过滤（2.06 秒）；直接重跑同一 Core 测试二进制全量 211 通过、0 失败、11 原有忽略、0 过滤。Catalog 动态关键字测试 5/5、真实徽章保活精确回归 1/1。证据是调度次序与行为，并非原生 GUI 首帧耗时；两壳累计门禁另行运行。
- 实现与关联验证提交：`3738e4e5`。
