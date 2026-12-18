# Issue 02 · 共享事件恢复、Tauri 全量替换与 OAuth 去重

Status: ready-for-agent
Blocked by: none

[S01 · 共享门面与事件恢复](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。直接后续为 [03](03-dual-shell-architecture-guards.md)、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）、[36](../../11-runtime-lifecycle/issues/36-quota-consistency.md)（S11）、[39](../../12-assets-and-caches/issues/39-tauri-web-asset-url-and-icon-ready-direct.md)（S12）。

## 目标与复现输入

当前 Tauri 的 `event_bridge.rs:121-141` 使用 `subscribe_with_marks()` 并在 `spawn_blocking` 中执行 `resync_snapshot()`，而 GPUI 的 `app_runtime.rs:317,374-391` 使用了普通 `core.events.subscribe()`：
1. 通道触发 `RecvError::Lagged` 时，GPUI 不会计算 `SignalMarks::missed_since`，永久丢失 `OAuthExpired`、`AffinityUpdated`、`CatalogSynced`、`UpdateCheckFinished`；
2. `app_runtime.rs:382` 在 GPUI 前台任务同步调用 `core.resync_snapshot()`，直接锁 `Mutex<Database>` 读取配额、缓存更新与 OAuth 快照，造成 UI 掉帧。

## 生产入口

- `crates/yezi-core/src/event_stream.rs`（新增）
- `crates/yezi-core/src/lib.rs`、`crates/yezi-core/src/runtime.rs:511-531`
- `apps/tauri/src-tauri/src/event_bridge.rs:1-180`
- `apps/gpui/src/app_runtime.rs:314-410`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `crates/yezi-core/src/event_stream.rs` 新增 `CoreEventStream` 与 `BridgedEvent { Event(CoreEvent), Resync { skipped: u64, snapshot: RuntimeSnapshot, missed_signals: Vec<CoreEvent> } }`。
2. `CoreEventStream` 内部强制通过 `runtime.events.subscribe_with_marks()` 维护 `seen: SignalMarks`；收到 `Lagged(skipped)` 时重新 `subscribe_with_marks()` 计算 `missed_since(&seen)`，通过 Core 已有 Tokio 句柄的 `spawn_blocking` 执行同步快照读取（门面异步时直接 await）（避免阻塞调用方/UI 线程），再产出 `BridgedEvent::Resync` 并更新 `seen`。
3. 重构 Tauri `event_bridge.rs` 与 GPUI `app_runtime.rs::spawn_core_event_pump` 共同消费 `CoreEventStream`（保留 GPUI 现有的批量帧预算 `MAX_BATCH_EVENTS` / `BATCH_BUDGET` 与 `retained`/`restored` 进度覆盖语义）。
4. 在 GPUI 收到 `BridgedEvent::Resync` 时依次分发 `snapshot` 与全部 `missed_signals`。
5. 只在 Core 维护订阅游标、补发规则和快照读取。检查 `runtime.rs:511` 的 `unwrap_or_default` 与 OAuth 加载结果，按字段保留读取成功、确实为空、读取失败三种状态。失败保留 UI 已知值并安排有界重试，确认登出才传 `null`，确认空列表才传 `[]`。配额以实例内最新状态为准，DB 只作冷启动回退。快照携带代际以拒绝迟到覆盖。
6. Tauri `event_bridge.rs` 消费同一份快照，不二次查库。保留原事件，增量发 `yezi://resync-snapshot`，包含成功的 `oauth_user`、`cached_updates` 字段。`useAppSubscriptions.ts` 仅替换存在的字段，兼容旧逐项事件且不重复追加。`Sidebar.tsx` 只读 App 下传状态，合并 `onOAuthExpired` 与 `yezi:oauth-changed` 的刷新。
7. 统一两壳快照与补发的顺序。重订阅后缓冲的新事件按序处理，旧会话的过期信号不得清空已重新登录的用户。GPUI 通过已有 Tokio 运行时调度阻塞工作，避免在 GPUI 前台直接依赖 Tokio 上下文。

## 实施验收清单

- [ ] 新增单元测试复现小容量 `EventHub` 触发 `Lagged`：验证 `CoreEventStream` 补发被淘汰的 `OAuthExpired`、`AffinityUpdated`、`CatalogSynced`、`UpdateCheckFinished` 并返回完整 `RuntimeSnapshot`。
- [ ] GPUI `app_runtime.rs` 单元测试验证 `Lagged` 后所有错过的信号类事件均被正确分发至监听器，且 `resync_snapshot` 在后台线程执行而非 UI 线程同步阻塞。
- [ ] Tauri `event_bridge.rs` 复用 `CoreEventStream`，不再重复维护 `SignalMarks` 滞后恢复代码。
- [ ] `cargo test --locked -p yezi-core --lib`、`cargo test --locked -p yezi-gpui`、`cargo test --locked -p yezi-tauri` 全绿。
- [ ] 两壳覆盖连续滞后、快照延迟期间的新更新、退出后重新登录、读库失败与真实空值。成功空列表能清掉旧更新，失败不会误登出。
- [ ] Tauri 冷启动身份信息只获取一次，22 接入后由聚合快照提供。过期事件最多一次刷新，Sidebar 不独立拉取。检查 Demo 与 snake_case 载荷。

## 边界与交付

保留原事件名与 `CoreEvent` 变体。新增快照事件按兼容方式扩展。

## Comments
