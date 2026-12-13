# Issue 05 · 有界批量消费 CoreEvent，复用下载任务元数据

Status: ready-for-agent
Priority: P0
Blocked by: 01
Spec: [GPUI-PERF-01 · 后台更新与局部重绘](../spec.md)

## Summary

`spawn_core_event_pump_with_rx` 为每条事件单独进入 `cx.update`。下载进度还会查目录解析任务元数据，而已存在的任务无需重新解析。将积压事件有界地交给主线程，保持顺序与恢复语义。

## Scope

涉及 `app_runtime.rs`、`stores/app_store/{mod,events}.rs`、`stores/download_store.rs` 和 `stores/tests.rs`。保留 `on_core_event`、`on_resync_snapshot` 及已有订阅释放语义。

## Implementation Details

1. 等待首条后仅用非阻塞接收读取积压。设置可测试的数量上限（初值 64）和短处理时间预算，先到者结束本批。满批后显式让出执行权，队列为空时不轮询、不等待凑满。
2. 每批一次主线程更新，原始监听者按接收顺序收到事件。先保留逐条状态转换，合并状态通知。仅在能证明等价时折叠同一任务连续数值更新，保留中间帧特有的文件名、消息与校验信息。
3. 下载任务命中既有索引时原地更新。首次发现或快照恢复缺失元数据时才解析，保持取消后迟到帧保护、安装方式与请求资产。
4. `recv` 和 `try_recv` 均处理滞后与关闭。先提交已取出的前缀，遇到滞后按现有 `resync_snapshot` 和恢复回调处理，随后再接收。关闭时提交尾批并退出，不能让旧进度覆盖已恢复终态。

## Acceptance Criteria

- [x] 在不触发滞后的充足容量通道中预装 256 条事件，批次长度不超过上限，更新次数小于事件数，原始回调无丢失且保序。首条孤立事件立即处理。
- [x] 持续积压时插入的前台任务能在队列清空前执行。时间预算用受控时钟验证，关闭无忙等。
- [x] 两个任务交错，穿插取消、安装、校验、失败、更新项、检查结束与 OAuth 失效。与逐条处理对照最终状态和副作用顺序，已存在任务的元数据重查为 0。
- [x] 小容量通道覆盖首条滞后、批中滞后、尾批关闭及订阅销毁，终态与恢复回调均正确。

## Verification

运行 `cargo test -p yezi-gpui core_event_pump`、`cargo test -p yezi-gpui download_store`、`cargo test -p yezi-gpui requested_asset_survives_progress_updates`。新增批中滞后测试，通过可控接收步骤构造竞态。

## Comments

- `cargo test -p yezi-gpui` 的三个筛选项 `core_event_pump`、`download_store`、`requested_asset_survives_progress_updates` 分别通过 6、5、1 项。GPUI 测试时钟下每条回调推进 1 ms，2 ms 预算将 5 条分成 2、2、1，持续积压期间前台任务在清空前执行。
- 通过回调在 `recv` 与 `try_recv` 之间写满容量 2 的通道并溢出。已接收的前缀先提交，快照覆盖的旧进度仍送达原始监听器，未恢复任务及新进度继续生效。另测首条滞后、退订和尾批关闭。
- 两个已有任务的交错事件与逐条处理对照，终态、请求资产、安装方式、校验结论和详情失效、Toast、OAuth 变更顺序一致，检查结束读取缓存，元数据重查 0 次。S2 两个首次发现的任务共解析 2 次，256 条原始回调保序，4 批各 64 条，状态通知 4 次。见[同机对照](../results.md)。
