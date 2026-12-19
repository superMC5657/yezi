# Issue 48 · 事件载荷与信号同步按测量结果优化

Status: needs-triage
Blocked by: 30, 36
Gate: EventHub: adopt

[S14 · 按实测启用的核心重构](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands) · [启用条件](../../../executor.md#gates)

条件实施工单。直接前置为 [30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）、[36](../../11-runtime-lifecycle/issues/36-quota-consistency.md)（S11）。没有直接后续。

仅在评估记录明确为 `EventHub: adopt` 且基线仍适用时启动。复测失效则保留现有实现，记录证据并退回 `needs-triage`。

## 目标与复现输入

当前 `crates/yezi-net/src/events.rs:41-63,141-145` 存在两处热路径开销：
1. `CoreEvent` 直接按值存放在 512 槽位 `broadcast` 环形缓冲区，所有槽位按最大变体 `UpdateItem`（含 `changelog` 等多个 `String`）对齐，且每个订阅者接收时都要深拷贝所有堆字符串；
2. 每次 `EventHub::emit`（含高频 `DownloadProgress`、`IconReady`）都要锁一次全局 `Mutex<SignalMarks>`，即使 `SignalMarks::observe` 对非信号事件直接空操作。

## 生产入口

- `crates/yezi-net/src/events.rs:40-200`
- `crates/yezi-core/src/event_stream.rs`
- `apps/tauri/src-tauri/src/event_bridge.rs`、`apps/gpui/src/app_runtime.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

载荷和标记可独立实施。未选择原子计数时保留短锁同步信号与订阅，避免在多处维护标记。

1. 将 `EventHub` 内部广播通道改为 `tokio::sync::broadcast::Sender<Arc<CoreEvent>>`（`subscribe` / `subscribe_with_marks` 返回 `Receiver<Arc<CoreEvent>>`），同时消除 `DownloadProgressEventExt::emit` 多余的 payload 克隆。
2. 仅在原子计数通过独立验证时，将 `SignalMarks` 内部 4 个单调计数器改为原子计数存储（`AtomicU64` + 仅保护 `last_update_check: Option<Arc<UpdateCheckFinished>>` 的短锁或顺序对齐机制）：
   - 对非信号事件（`DownloadProgress`、`IconReady`、`QuotaUpdated`、`WatchUpdated`、`UpdateCheckProgress`、`UpdateItemFound`），`emit` 路径零 `Mutex` 加锁直接 `tx.send(Arc::new(event))`；
   - 保证 `subscribe_with_marks()` 与 4 类信号事件之间的线性化顺序不被破坏（订阅起点之后收到的信号不会与 `missed_since` 出现窗口漏算）。
3. 增加 `dropped_no_subscriber: AtomicU64` 诊断计数器与只读查询接口 `dropped_count()`。
4. 同步适配 `CoreEventStream`、`event_bridge.rs`、`app_runtime.rs` 与 `EventRecorder` / `architecture_guards.rs`。

仅实施 30 中分别通过对照实验的子项。记录其余子项保留原实现的证据。

## 实施验收清单

- [ ] 若启用共享载荷，`EventHub` 广播载荷为 `Arc<CoreEvent>`，多订阅者收到同一事件的 `Arc::ptr_eq` 为真（零深拷贝）。
- [ ] 若启用非信号快速路径，高频非信号事件 `emit` 不再获取 `Mutex<SignalMarks>`。
- [ ] 多线程并发压测（并发 `emit` 信号事件 + 并发 `subscribe_with_marks` + 触发 `Lagged`）证明不存在漏发信号窗口。
- [ ] `cargo test --locked -p yezi-net --lib`、`cargo test --locked -p yezi-core --test architecture_guards`、`cargo test --locked -p yezi-gpui`、`cargo test --locked -p yezi-tauri` 全绿。
- [ ] 与 30 同条件复测。实际收益不足或发生回退则恢复原实现，并记录结论。

## 边界与交付

保持 `CoreEvent` 全部变体及序列化 JSON 格式完全兼容，不改变前端事件名。

## Comments

- 30（`f6af5594`）的最终判断是 **EventHub: keep**；四订阅者压力档不能代替目前每壳单订阅的场景。本票保持条件未触发，没有替换生产事件总线。
