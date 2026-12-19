# Issue 02 · 共享事件恢复、Tauri 全量替换与 OAuth 去重

Status: resolved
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

- [x] 新增单元测试复现小容量 `EventHub` 触发 `Lagged`：验证 `CoreEventStream` 补发被淘汰的 `OAuthExpired`、`AffinityUpdated`、`CatalogSynced`、`UpdateCheckFinished` 并返回完整 `RuntimeSnapshot`。
- [x] GPUI `app_runtime.rs` 单元测试验证 `Lagged` 后所有错过的信号类事件均被正确分发至监听器，且 `resync_snapshot` 在后台线程执行而非 UI 线程同步阻塞。
- [x] Tauri `event_bridge.rs` 复用 `CoreEventStream`，不再重复维护 `SignalMarks` 滞后恢复代码。
- [x] `cargo test --locked -p yezi-core --lib`、`cargo test --locked -p yezi-gpui`、`cargo test --locked -p yezi-tauri` 全绿。
- [x] 两壳覆盖连续滞后、快照延迟期间的新更新、退出后重新登录、读库失败与真实空值。成功空列表能清掉旧更新，失败不会误登出。
- [x] Tauri 冷启动身份信息只获取一次，22 接入后由聚合快照提供。过期事件最多一次刷新，Sidebar 不独立拉取。检查 Demo 与 snake_case 载荷。

## 边界与交付

保留原事件名与 `CoreEvent` 变体。新增快照事件按兼容方式扩展。

## Comments

- 修改前（Linux 云端，HEAD `78bd06c8`）：源代码核对：Tauri 在滞后后先补信号再自行查库；GPUI 裸订阅、在前台同步读取快照；更新缓存两处读取错误折为默认空列表；Sidebar 与 App 独立获取身份，过期回调直接读取后又派发刷新。原有小通道测试只期望最后两个事件，未检查已淘汰信号。
- 实施路径：`CoreEventStream` 在同一发布边界切换已标记订阅，保留未覆盖的临时事件，先派快照、再补信号、再处理新事件；快照由实例 Tokio 阻塞线程读取，失败字段只重试一次。OAuth 登出是显式 null；列表清空是显式 []；失败不发送该字段。主机配额由实例内最新观察覆盖冷启动读值。两壳分别保留快照读前的界面版本，拒绝迟到覆盖。Tauri 保留旧事件并新增整表替换，Sidebar 改为只读 App 提供的身份。
- Linux 云端前端：在 `apps/tauri` 运行 `node_modules/.bin/vitest run --maxWorkers 1 src/app/hooks/useAppSubscriptions.test.tsx src/app/hooks/useUpdatesState.test.tsx src/components/Sidebar.test.tsx src/components/OAuthAccountCard.test.tsx src/components/OAuthAccountCard.poll-leak.test.tsx`，5 个文件 62/62 通过。覆盖 StrictMode 双挂载仍共用一次身份启动读取、过期不重复读、快照迟到/读取期间重新登录、缺失字段与明确 null/[]、直播新增行不被迟到快照清除。未运行桌面原生；Demo 构建与工作区门禁由集成验收单列。
- Core/GPUI 新增针对容量 2、连续溢出、切换瞬间发布事件、SQL/JSON 故障、配额未落库、阻塞读期间 GPUI 主线程继续运行、代际与空值的回归。Rust 第一次运行遇到同期修改导致的 lockfile 漂移；锁修正后的运行因云端执行环境重启而中断。待重新验证后再勾选；当前不计 Rust 通过。
- 同轮 TypeScript 全前端静态检查 `node_modules/.bin/tsc --noEmit` 返回 0。
- GPUI 首轮回归：以已编译的测试二进制、三个既定云端过滤项与 `--exact app_runtime::tests::core_event_pump_commits_prefix_before_mid_batch_lag --test-threads=1 --nocapture` 复现失败。栈回溯显示失败来自 GPUI 测试调度器不允许真实 Tokio 阻塞线程唤醒（`Detected activity on thread ... Your test is not deterministic`），不是事件顺序断言。仅让该测试与相邻慢库用例一样显式允许等待外部唤醒；保留 `[1,0,3,4]`、快照终态及后续实时进度的原断言。待主代理统一重建复验。
- 冻结 01+02 代码快照的 Linux Core `cargo test --locked -p yezi-core --lib` 完成：208 通过、0 失败、11 配置内 ignored。02 的连续容量 2 溢出、跨切换保留新事件、SQL/JSON 三态和未落库配额测试均通过；GPUI 与 Tauri 总门禁仍另行复验。
- GPUI 冻结二进制两条单例实跑通过（均 `--test-threads=1 --nocapture`，仅应用三个约定 skip）：`core_event_pump_commits_prefix_before_mid_batch_lag` 与 `core_event_pump_triggers_resync_snapshot_on_lagged`；保留原先前缀→恢复→留存 `[1,0,3,4]` 和四信号补发→更新进度顺序；锁库期间界面还能发出新事件。冻结全套仍有独立的 Tokio 栈溢出待定位，不能记为通过。
- Tauri 设置页与 Sidebar 共用 App 身份，Standalone 卡仍可自己读。真实 App+Settings jsdom 测试通过：StrictMode 下开设置仍共一次初始读取；可见卡片收到过期只触发一次读取；点击设备重登成功后只读一次新身份，随后迟到的旧请求和恢复快照不能覆盖。与卡片独立回归共 8/8，静态 `tsc --noEmit` 通过。新增五文件同树接回冻结集成前端；未跑原生和 22 聚合入口。
- 设置页修订后相关前端辨析扩大为 7 文件、87/87；冻结 Rust Tauri 测试确认 `oauth_user` / `cached_updates` 的 snake_case 载荷与省略、null、[] 区分。Demo 构建在 01+02 初次冻结执行；22 未来接入聚合快照后需复验当前不重复读取约束，不作为本票前置。
- 旧 HTTP 401 的请求代际：冻结 v2 的两条真实回环 GitHub 请求带 A 凭据发出，等待 B 登录写库后才返回 401。修复前必现旧 401 发布失效事件；修复后不发事件、不动 B 的内存或 SQLite 凭据，正在补拉身份的旧请求也只返回当前 B 的快照。新登录沿用同一令牌仍推进代际，已经进入队列的旧 401 在库锁内复核后丢弃；当前会话真实 401 仍先吊销并标记过期，再发布原事件。代际绑定实际送出的认证头，不向界面增加身份查询；32 执行器在发送前捕获，重试沿用身份证明。
- 对 7551b2b2 独立重放包含事件、设置和 401 世代修复的 02 候选。Linux 独立构建目录：cargo test --locked -p yezi-core --lib 211 通过、0 失败、11 原配置 ignored；同命令分别选 yezi-net 为 138/138，yezi-catalog 为 462/462。含两个 Core 世代回归与 32 真实回环 401 回归。以上不是新候选的完整 GPUI/Tauri 验收；两壳合并 05/07 后另验，不复用前一次的 v2 门禁结论。

- 最终联合树 `63eb9a8391137987ca65ba2d5f59deefc4309917`：Linux Core 库 215 通过（11 既有忽略）、架构 15/15、升级桥 5/5；GPUI 454 通过（3 既有忽略、仅本机规定的 3 个 socket 过滤）；Tauri 默认特性于独立真实 dpkg 环境共 10/10；Tauri 前端类型、生产、Demo 与 1868/1868 测试均通过。实际二进制包含并通过旧 A HTTP 401 与队列内同令牌重新登录、迟到快照、缺失和真正空值、事件批次中途滞后回放。测试树复用 07 的启动维护；无 Windows/macOS 或原生 WebView 声明。
- 实现与关联验证提交：`4329ea52`。
