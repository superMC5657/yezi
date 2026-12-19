# Issue 37 · 周期性缓存维护与无界表裁剪治理

Status: resolved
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

- [x] 新增单元测试验证 4 个新裁剪 DAO：`app_icon_cycles` 保护已安装/收藏项不被删、`icon_cache_meta` 清理孤儿行、`user_feed_feedback` 物理删除超 90 天记录、`lifecycle_operations` 仅删终态记录绝不删未完成恢复记录。
- [x] 周期维护协程在 `CoreRuntime::shutdown()` 时立刻退出不等待 6h 定时器。
- [x] `cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-core --lib -- runtime` 全绿。

## 边界与交付

严禁删除任何 `lifecycle_operations` 非终态记录或正在被引用的恢复记录。

## Comments

### 实施与验收 · Dot 云端 Linux

- 保留唯一的 07/34 托管维护入口：3 秒后首轮，随后每 6 小时，上一轮阻塞任务完成之前不重入，过期周期不补跑。启用/禁用开关未变。关闭可立即取消 6 小时计时器；已进入阻塞池的处理仍被追踪，不把未完成写入假报为已排空。
- 四组 DAO 均在 SQLite 单事务中处理，不在事务或持库锁时扫描目录、哈希文件或删盘。图标状态容量为 2,000，手选、收录、本地库、安装、收藏、关注及 Star 记录优先保留；浏览流水参与淘汰顺序，不刷新图标下载的有效期。图标清单只有完整读盘才生效，扫描开始当秒及之后写入的元数据留到下一轮；周期与写后配额共用既有排他守卫，并在同实例发表闸门内再读保护集合。远端/数据 URI 发表以及手选查文件到提交受互斥保护，取消请求也不会提前放掉仍在执行落盘的 guard。若已有发表则本轮让开，若旧扫先开始则新发表异步等它结束。不会淘汰保护快照中已有的用户文件、未知文件或在写临时文件；不声称能约束其他进程直接修改目录。推荐负反馈 90 天到期即物理删行，与现有读取边界相同。
- 卸载历史和已确认终态的操作各保留最近 500 条，恢复证据是额外保留项。未完成、未知状态及无从辨认的内容默认保留；保留 `committed`、发布中、deb 待核对、当前安装/收据绑定、隔离备份、Windows 扫描与备份链以及外部安装待验证。裁剪后重开 SQLite，真实恢复查询仍能读回原记录；注入第二表删除失败后，第一表也完整回滚。没有触碰用户数据、凭据、CI 或两壳实现。
- 改前固定 `439e87d50ecc2d03f7fc36b06c927f12eac08bf0` 加同一观测，真实 Core+SQLite 首轮清除成功，打开期间新产生的旧趋势行在推进 6 小时后仍存在（exit 101）；改后同一输入两轮均实际清除。真实默认容量夹具从 `(2005, 505, 506)` 裁到 `(2000, 500, 501)`，最后一个是仍需恢复的操作；6 小时前 1ms 仍有负反馈行，到期后物理删除。新 OS 子进程重建 Core 后，仍读到收藏图标和待恢复操作。实际目录入口为非目录时保全元数据；普通文件在读到第一项后消失导致部分清单错误，第一项仍未被淘汰。恢复正确目录后只删孤儿和可淘汰的缓存，保留固定图标和其他文件。真实手选与回环替换在旧扫进行时不会提前发表文件或元数据，旧扫退出后正确提交。等待中的计时器经实际 shutdown 收回，不推进虚拟时钟。
- 实际 `cargo test --locked --offline -p yezi-db --lib` **139/0**（受测 DB crate 与最终源逐文件相同）；Core `--lib -- runtime` **28/0**（1 仓库原 ignored，其余 220 仅按此定向名字过滤）；Catalog **468/0**（含 3 条新增真实并发/部分扫描回归），架构守卫 **24/0**。最终源 `cargo fmt --all -- --check`、DB/Core/Catalog 严格 Clippy `--all-targets -- -D warnings` exit 0。中间版本保留测试 auto-deref 的 strict 红及 Core 包装脚本未记录退出码的事实，均在最终冻结源重跑并记录 exit 0。未运行原生 Windows/macOS；Windows 备份链只验证 SQLite 引用完整性。

- 本地实现提交：`fca9fd1a`。
