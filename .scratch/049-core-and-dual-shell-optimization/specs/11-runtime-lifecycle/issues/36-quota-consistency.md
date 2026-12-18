# Issue 36 · 配额即时广播、快照一致性与合并落库

Status: resolved
Blocked by: 02, 22, 34

[S11 · 任务关停、实例隔离与缓存维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[34](34-task-tracker-and-concurrency-gates.md)。直接后续为 [37](37-periodic-cache-maintenance.md)、[46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）、[48](../../14-conditional-rollout/issues/48-eventhub-optimization.md)（S14）。

## 目标与复现输入

配额事件即时展示，减少逐条 SQLite 写入，保证重同步和启动读取最新值。

## 生产入口

`crates/yezi-core/src/runtime.rs` 的 quota 接收、重同步与关闭逻辑，`services/facades.rs`、`yezi-db` 配额 DAO 与两壳订阅。

## 实施范围

1. 复用 02 的实例内权威状态，按账号/主机和代际先更新再广播。02、22 的快照和设置页读同一来源，禁止用落后的 DB 值覆盖新事件。
2. 合并脏项，约 1.5 秒定时单事务写入。成功只清除已写版本，新事件与失败项保留重试。持续事件不能无限推迟落库。
3. 接入 34 的退出顺序，停止生产后排空接收队列和最终写入，失败可观测。切换账号或 401 后隔离旧数据。

## 实施验收清单

- [x] 使用可控时钟在一个周期内发送 50 次事件，均即时广播，连同关停最多两次批写。未刷新时触发 Lagged 与启动快照，均看到最新值。
- [x] 覆盖持续事件、乱序、失败重试、写入途中再更新、登出与退出重启。运行 Core、DB 和两壳回归。

## 边界与交付

独立于数据库连接池选型，复用现有写事务。

## Comments

### 实现与实测口径

- 在 34 已签 `76ea970c` 上用同一实际 Core 暂停时钟探针做红/绿：50 个观测不让工作协程先运行，旧版只更新影子状态、即时广播 0 次（exit 101），候选即时广播 50 次。旧 DAO 的同一建表与 UPSERT 在真实临时 SQLite WAL 独立重放为 50 个提交；候选 Core 原生重复用例在未写入时从设置门面、22 初始快照和 02 真 Lagged 恢复都见最新值。WAL 第一次固定周期提交 1 次，额外退出更新合计 2 次；用新 Core 和新 SQLite 连接重启读回。上述是通知与提交次数，不是时延或整帧性能比例。
- 真实 HTTP 路径在请求发送前绑定实例与凭据世代；匿名本地桩测同世代及已结束世代的两个反序回复，保持已观察的新窗口。账号状态测试使用本地合成状态，不向 HTTP 传输或记录凭据。真实 401 后先吊销、再以同一配额事件传达清除；同名同令牌重新登录也不给旧回复、旧排队写或旧持久值重新贴标签。GitHub 配额行只在所有权匹配时恢复，旧数据库的无来源值不回填；旧登录可在首次新批写后直接持久化，不需要重登。不改变主机令牌列或其他主机的观测。
- 接受时先改实例影子状态再广播，写者在固定约 1.5 秒周期收包、阻塞池单事务按 host 合并。真实 SQLite busy fixture 不依赖新增观测即可在下一周期重试；事务第二 host 触发失败时首项不泄漏，脏版本保留，恢复后两项在新连接读回。实际写锁尚未释放时，新值即时可见，前批结束不能删除后继版本，持续入流也不饿死周期。34 停生产后关接收、排空并最终写，不改其 shutdown bool 的「是否排空」含义；终批真实 SQLite 错误会记录未持久化，不报告成功写库。
- 02 事件 fence 后已包含于快照的旧配额帧通过运行内 revision 截断；不改变旧配额事件 JSON。Tauri 已有 recovery envelope 追加可选 `host_quotas`，缺失保留、真正空清除，初始迟到、旧代及重复终帧不回滚。对旧 React 真设置行，同一滞后空快照用例如预期失败；候选原 React 行、注册 Tauri IPC 与 MockRuntime 事件桥、GPUI 实际事件泵/设置行各自验证。
- 宽回归发现候选初版深 README 查询在默认栈溢出；正式 35 对照同名绿。将观测序号存入共享状态、只在 HTTP future 中持有轻量 quota stamp 后，同名加相邻三条默认栈 4/4；未扩大运行/测试栈。最终 strict 修正仅去掉一个测试路径多余引用，并复跑配额组。原先假定下一帧就是 OAuthExpired 的五条宽回归也保留红记录。修后逐条匹配两条配额清除、一次原有过期事件和零重复，旧代仍不得发任何额外事件或吊销新账号。GPUI 对配额只通知对应资源，门禁通过推进真实前台调度和计数实际 Lagged 验证，未加全局重绘。
- 正式 35 之上冻结候选，实际 Linux 回归：Core 单元 234（11 个既有 ignored）、DB 134、Net 145、Catalog 465、架构 24、GPUI 491（3 个既有 ignored；3 个本云固定 socket 过滤）、Tauri Linux MockRuntime 与 IPC 33；Tauri 前端类型检查与 186 文件 / 1980 测试、正式和 Demo 产物均通过。Rust 格式与全工作区全目标 Clippy -D warnings 均通过。仅 GPUI 在本云按约定跳过三个单实例 Unix socket 用例；未验实际 WebView 或原生 Windows/macOS。

- 合并后的实现与回归提交：`439e87d5`。
