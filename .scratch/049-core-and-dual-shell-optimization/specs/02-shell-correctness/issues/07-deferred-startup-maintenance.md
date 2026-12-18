# Issue 07 · 冷启动维护任务异步延迟化

Status: ready-for-agent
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

- [ ] `CoreRuntime::bootstrap` 同步路径不再扫描 `icons/` 或 `assets/` 目录，也不执行过期缓存全表裁剪。
- [ ] 新增回归测试：在 `background_tasks = true` 且缩短延迟（或显式 helper）下确认维护任务执行并响应 `CoreRuntime` Drop 提前取消；在 `background_tasks = false` 时 `bootstrap` 返回前不改动目录缓存文件。
- [ ] `cargo test --locked -p yezi-core --lib -- runtime` 全绿。

## 边界与交付

仅调整执行时机，不改变各裁剪函数本身的淘汰规则（长会话周期与无界表补齐留给 37）。

## Comments
