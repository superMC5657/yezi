# Issue 37 · 周期性缓存维护与无界表裁剪治理

Status: ready-for-agent
Blocked by: 07, 13, 34, 36

[S11 · 任务关停、实例隔离与缓存维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [07](../../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[13](../../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[34](34-task-tracker-and-concurrency-gates.md)、[36](36-quota-consistency.md)。直接后续为 [40](../../12-assets-and-caches/issues/40-core-icon-tone-persistence.md)（S12）、[46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）。

## 目标与复现输入

1. `prune_bounded_caches`、`prune_expired_trend_board_cache`、`prune_starred_feed_cache` 仅在启动期执行一次，长会话运行的客户端缓存表会持续膨胀；
2. `icon_cache_meta`、`app_icon_cycles`、`user_feed_feedback`（90 天 TTL 仅读时过滤从不删除）、`uninstall_history`、`lifecycle_operations` 均无任何容量上限或过期清理机制。

## 生产入口

- `crates/yezi-db/src/{icon_cycle.rs,cache.rs,affinity.rs,lifecycle.rs}`
- `crates/yezi-core/src/runtime.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `yezi-db` 新增对应裁剪 DAO（全部单事务、零 FS 操作）：
   - `prune_app_icon_cycles(max_rows: usize)`：按最近访问 LRU 保留上限（默认 2,000 行），保护已收录/本地库/已安装/收藏/关注应用的图标记录不被误删；
   - `prune_orphan_icon_cache_meta(existing_files: &HashSet<String>)`：根据锁外扫描到的 `icons/` 现存文件名清理 SQLite 中已失效的孤儿行；
   - `prune_expired_feed_feedback(now_secs: i64, ttl_secs: i64)`：物理删除超过 90 天的过期负反馈；
   - `prune_terminal_history_tables(max_uninstall_rows: usize, max_lifecycle_ops: usize)`：对 `uninstall_history` 与**已终态** `lifecycle_operations`（严禁删除任何未完成/待恢复操作记录！）按时间保留最近 500 条。
2. 将 07 的启动延迟维护任务升级为 `CoreRuntime` 托管的周期维护协程：启动延迟 3s 执行首轮，随后每 6 小时执行一轮（经 `tokio::select!` 响应 `CancellationToken`，复用后台写事务与锁外磁盘扫描，并受 `lru_prune_in_flight` 守卫）。

图标元数据随对应图标失效，40 新增色调时复用这一清理流程。退出与上一轮未完成时禁止重复启动。备份和恢复记录有引用时优先保留。

## 实施验收清单

- [ ] 新增单元测试验证 4 个新裁剪 DAO：`app_icon_cycles` 保护已安装/收藏项不被删、`icon_cache_meta` 清理孤儿行、`user_feed_feedback` 物理删除超 90 天记录、`lifecycle_operations` 仅删终态记录绝不删未完成恢复记录。
- [ ] 周期维护协程在 `CoreRuntime::shutdown()` 时立刻退出不等待 6h 定时器。
- [ ] `cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-core --lib -- runtime` 全绿。

## 边界与交付

严禁删除任何 `lifecycle_operations` 非终态记录或正在被引用的恢复记录。

## Comments
