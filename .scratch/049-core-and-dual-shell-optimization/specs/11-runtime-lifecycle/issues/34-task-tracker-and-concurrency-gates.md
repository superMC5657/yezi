# Issue 34 · `CoreRuntime` 任务托管、`shutdown()` 与全局并发闸门

Status: resolved
Blocked by: 07, 12, 33

[S11 · 任务关停、实例隔离与缓存维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [07](../../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[33](../../10-http-requests/issues/33-generic-singleflight-adoption.md)（S10）。直接后续为 [35](35-runtime-isolation.md)、[36](36-quota-consistency.md)、[37](37-periodic-cache-maintenance.md)。

## 目标与复现输入

1. `icons/lanes.rs:293-299`（`spawn_icon_fetch_lane`）、`icons/cache.rs:678-695`（`spawn_cache_selected_icon`，且漏传 `RuntimeSignals`）、`recommend/sync.rs:63-74`（`spawn_github_affinity_sync`）、LRU 盘扫任务与 `runtime.rs` 后台协程均为 fire-and-forget 游离任务，既无 `JoinHandle` 也无法在关停或世代切换时中止在途请求；
2. 每次 `spawn_icon_fetch_lane` 自带独立 `buffer_unordered(5)`，快速搜索/切页会叠加多代 `generations * 5 * 3` 并发请求；`spawn_cache_selected_icon` 与跨详情 `checksum` 拉取均无全局并发上限；LRU 盘扫无并发防重入守卫。

## 生产入口

- `Cargo.toml`、`crates/yezi-core/Cargo.toml`、`crates/yezi-catalog/Cargo.toml`
- `crates/yezi-core/src/{lib.rs,runtime.rs:175-186,390-510}`
- `crates/yezi-catalog/src/{lib.rs,icons/{lanes.rs,fetch.rs,cache.rs,probe.rs},github/detail_fetch/checksum.rs,recommend/sync.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在根 `Cargo.toml` `[workspace.dependencies]` 声明已在 `Cargo.lock` 的 `tokio-util = { version = "0.7", features = ["rt"] }`。
2. 在 `CoreRuntime` / `AppState`（经 `CatalogHost` 暴露）引入：
   - `tasks: TaskTracker` + `cancel: CancellationToken`；
   - `spawn_managed(fut)` 统一自动包裹 `signals.scope(...)` 与 `cancel.child_token()`；
   - `pub async fn shutdown(&self)`：触发 `cancel.cancel()`、`tasks.close()`、限时等待 `tasks.wait()` 排空，确认重要写入完成后再释放数据库资源。
3. 改造所有游离后台任务全部经 `spawn_managed` 派生：
   - `IconLane` 每次 `advance()` 时取消上一世代的 `child_token`（真正中止在途 HTTP 探测/下载，而非仅等下一循环检查 `should_stop`）；
   - `spawn_cache_selected_icon`、`spawn_github_affinity_sync` 与 LRU 盘扫全部纳入托管并继承 `RuntimeSignals::scope`。
4. 引入实例级共享并发闸门：
   - `icon_probe_semaphore`（全局上限如 8）覆盖全部通道与 `spawn_cache_selected_icon`；
   - `checksum_fetch_semaphore`（全局上限如 6）覆盖并发详情校验和拉取；
   - `lru_prune_in_flight: AtomicBool` 防止同一目录并发执行多次全盘 LRU 扫描。

接管 07 的同一维护任务。区分视图取消、共享请求和必须完成的业务写入，不能在关停时直接丢弃已确认的安装、设置与配额写入。

## 实施验收清单

- [x] 生产源码中 `yezi-catalog` 与 `yezi-core` 零未托管的游离 `tokio::spawn`（全部纳入 `TaskTracker` 或明确的请求作用域任务）。
- [x] 新增世代取消单测：在慢 HTTP 桩上连续触发 3 次 `spawn_icon_fetch_lane`，前两代在途请求被立即取消，同时峰值并发请求数严格不超过 `icon_probe_semaphore` 上限。
- [x] 新增 `CoreRuntime::shutdown()` 单测：在途后台同步与图标任务在关停后迅速退出且 `tasks.is_empty()` 与 必要写入可在重启后读回。
- [x] `cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib` 全绿。

## 边界与交付

同步在 Tauri 与 GPUI 退出钩子接入优雅关停（若退出时间受限设合理排空上限如 2s，不卡死进程退出）。

## Comments

### 实施证据 · Dot 云端 Linux
- 明确区分视图取消（24）、有其他等待者的合并读取（33）、运行时取消组、不可取消的已受理写和可排空的配额/认证接收器。本实例关停先关闭任务准入（不是只关 TaskTracker），取消后台读取，等待已受理写；信号处理器显式关闭接收端、按 FIFO 消费已排队消息，即使外部仍持有发送端也能终止。07 启动维护和 Net 的启动 OS 代理冷探测也由本实例托管；已进入阻塞池的回收仍受 tracker 跟踪，短预算超时明确返回未排空。已受理安装/写入允许在 UI 循环退出后继续完成，不能为满足时限硬杀。
- GPUI 同键 FIFO 在 `enqueue` 而不是队首执行时登记；窗口线程的每条 SQLite 保存也在受理时登记。Tauri IPC 偏好和设置写及已受理安装、卸载、清理等不随其界面回执取消。保留 Core 的 401 认证世代核验，不为关停改 ACK 或配额顺序。
- 改前冻结 `4f3349f9f862ba022186eceb243f2bff22738f8f`（含 33）：真实回环 12 路选中图标响应体都从服务器开始但尚未结束；Core Drop 后保留一个 `RuntimeSignals` sender，真实 SQLite 仍被配额接收器持有。两个探针使用实际非缓存 ELF，首次探针 Option 类型编译错误保留，无业务断言修改。
- 改后同样请求输入实际图标响应体同时读取 **12 → 8**，12 项全结算；三代图标读前两条连接已收到部分响应体后均由真实网络取消关闭，第三条正常完成；12 份校验清单真实读取峰值 **6**，结果 12/12。定向探针仅用本地回环，不访问公开服务；峰值统计的是服务器已收到请求且响应体仍打开的连接，不是任务队列长度。
- 持久化负控先挂住一个真实阻塞任务和一个已经受理的写；短预算返回未排空，读取消可见，阻塞工作仍被真实跟踪，完成后的 tracker 为空。另一个 sender 存活时旧 DB 不再被持有，新开 SQLite 可读到已确认窗口尺寸、偏好、quota 23 和有效 401 撤销。真实 Linux AppImage 安装在慢请求阶段丢弃回执，退出等待其完成，新开 SQLite 和实盘校验全部 5,000,000 字节与登记摘要一致。
- 两壳从真实冻结源码重编并固定 ELF。GPUI 的实际 TestPlatform `App::shutdown` 触发最后窗口采样、已丢弃 UI 回执的 FIFO 仍保存最终偏好；全包 **486 通过、0 失败**（3 项原有手工帧 ignored；仅过滤 Dot Linux 明确列出的三项 socket 测试）。最终 V10 相对受测 GPUI 的 V8 仅修改两份 Tauri 文件。
- 最终 Tauri V10 的真实 MockRuntime 在正常 `ExitRequested` 保持事件循环可运行，走第二次请求和最终 `Exit`，排空后新开 SQLite 复验写入。明确分别跑未建 bridge 的对照和真实建桥，两组最终都仅有 **1 个** Mock 管理器残余 Core 引用、外部 owner 丢弃后 Weak 均存活；真正 bridge future 独立持有的 Core 引用在 Ready 可见、退出后已释放，建桥不增加残余引用（实际配对记录 `(1, true)` / `(1, true)`，`bridge_reference_released=true`）。V8 直接断言所有 Mock Core 全局释放的失败保留，最终没有把任务释放误报成整个 Mock/OS 已释放。Tauri 全包 **31/31**（manual archive 用私有真实 dpkg，无过滤）。未运行 Windows/macOS 原生、实体 Linux 桌面或真实 WebView。
- 同一最终生产 Core/Catalog/Net 源的 `cargo test --locked --offline … --lib`：Catalog **462/462**、Core **226 通过 / 0 失败**（11 原 ignored、0 过滤）、Net **143/143**；架构守卫 **24/24**。保留最初从 `/tmp` 启动触发既有 scanner 路径前提、以及 task-local 合成 DEB_API 未随新 worker 继承的红日志；通过非临时工作目录和测试专属 scope 继承重跑，未放宽守卫、fixture 或断言，最终确认原安装→重启→更新→移除通过。
- 严格 Clippy 初次的重复属性、趋势 helper 8/7 参数均源自 33，已单独在 `6a159dcc` 修复，不夹入本票。额外验证真实 SQLite 趋势 L2：非 force 命中现存数据，force 进入上游加载分支，认证世代改变后的旧响应不覆盖持久缓存；Net 已通过带凭据的实际 HTTP 401 世代回归和 Catalog 的 ETag/304 真实用例。
- V9b 架构守卫正确拒绝了把 Core 事件流创建移入测试适配 helper 的实现（23/24，保留失败证据）。V10 保持生产 `event_bridge::spawn` 实际创建事件流，Mock 通过同一入口只观察清理，未改守卫；最终架构守卫、`cargo fmt --all -- --check`、`cargo check --locked --offline --workspace --all-targets`、GPUI 和 Tauri 的 `cargo clippy --locked --offline --all-targets -- -D warnings` 均 exit 0。最终 GPUI/Core/Catalog/Net 源与对应全功能 ELF 的受测源一致；仅最终两份 Tauri 文件重新编译与验收。
- 实现与关联验证提交：`76ea970c`。
