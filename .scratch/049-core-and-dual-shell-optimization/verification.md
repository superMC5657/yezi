# 049 · 集成验收记录

[执行计划](executor.md) · [测量方法](executor.md#measure) · [验证命令](executor.md#test-commands) · [结束条件](executor.md#release)

实施基线为 `78bd06c87d54540b2165e88e027f20af736dbdb8`（在规格所述 `712eed82` 之后，已包含 048）。只核验 049 增量。下表仅汇总受测提交与证据，`—` 表示尚无记录。工单中的 `Status`、验收清单和 `## Comments` 是进度依据。每轮复验保留前次结论，注明受测环境和未覆盖平台。

## 分规格验收

| 分规格 | 工单 | 受测提交 | 验证结果与未完成项 |
|---|---|---|---|
| [S01 · 共享门面与事件恢复](specs/01-core-entry/spec.md) | 01–03 | `7551b2b2`（01）、`4329ea52`（02）、`0e8e5e55`（01 日志）、`079162ea`（03） | 两壳共用实例门面，128 个 Tauri 命令的名称和参数不变；直接带状态调用 109→0。独立拆分的 01 门面回归 6/6。Linux 冻结集成树：Core 208 通过（11 原有忽略）；GPUI 451 通过（3 原有忽略、仅 3 个本机 socket 过滤），两个默认栈溢出回归分别 1/1。Tauri 全部 10 项 Rust harness 均在私有真实 dpkg 数据库中通过；非真实系统 GUI。前端 1866/1866。02 联合复测（含 05、07）：Core 235 通过（11 既有忽略）；GPUI 454 通过（3 既有忽略、3 本机过滤）；私有 dpkg 中 Tauri Rust 10/10，Tauri 前端 1868/1868。旧会话的迟到 401 不再撤销新账号，当前有效请求的真实 401 仍先撤销再通知。01 的日志目录创建/导出两条真实调度回归在旧版均红；改后私有 dpkg 中 Tauri 21/21，系统文件对话框与原生 WebView 不在这次验证内。03 架构门禁 24/24，严格工作区 Clippy 全 targets 通过；它当时精确约束 GPUI 的两条旧同步读，12 已移除这两条例外。 |
| [S02 · 交互对齐、短超时与启动维护](specs/02-shell-correctness/spec.md) | 04–07 | `05020139`（04）、`bf7bf285`（05）、`461e317c`（06）、`3738e4e5`（07） | 04 单票干净重放：8 个测试文件 179/179；生产构建通过，26 个 JS 中无开发态 IPC 残留。06：Net 131/131，Catalog 449/449，含 11 个图标探测测试；07 单票干净重放：启动维护延迟 3 秒，禁用时不启动，未开始可取消；Core 211 通过（11 原有忽略）、Catalog 定向 5/5 + 独立回环首屏徽章 1/1。05：单票 Tauri 1863/1863；联合树 GPUI 454 通过，3 既有忽略、仅本机 3 个 socket 过滤。确切验证修复/删除动作区分、残留目录不可打开时的提示、历史操作和末页、真实本地时区及动态 UTC。 |
| [S03 · 旧库迁移、查询与推荐](specs/03-sqlite-queries/spec.md) | 08–11 | `00463397`（08）、`0e303a65`（09）、`0fe2c7b9`（10）、`5c5af0f3`（11） | 08 在云端 Linux 执行 `cargo test --locked -p yezi-db --lib`：123/123；`cargo test --locked -p yezi-core --test tauri_upgrade_bridge`：5/5。包含旧库重开、回滚和重试，不代表原生桌面验收。09：DB 128/128，包括 SQLite 实际绑定上限 999 下处理 1,201 项。11：推荐 32/32、Catalog 449/449；366 款目录测试的 546 份排序及理由快照逐字一致；30 遍分词与中文链分配 1,642,830→827,970，9 轮中位 237.6→140.8 ms。10：同样 20 条未收录记录使用的真实 SQLite 语句数 63→5；隔离候选 Catalog 453/453、旧库升级 5/5、Core 多清单 HTTP 9/9，覆盖缓存损坏后不发条件请求、修复后恢复。冻结 `0fe2c7b9` 加 `5b7f3c33` 的单行严格 lint 修正：工作区 all-targets、严格 Clippy、DB 130/130、Catalog 453/453、Recommend 32/32、升级桥 5/5、架构 15/15 均通过。前端 1861/1861 及两种构建通过。整仓一次运行 1972 通过、1 失败、21 已有忽略、3 云端 socket 过滤（exit 101）；同一 Scanner 二进制在仓库内可写 HOME 全量 78 通过、3 已有忽略、0 过滤。前次唯一失败是只读 HOME 无法创建目录；/tmp 又被既有路径过滤排除。未把拆分复验写成原整仓命令通过。 |
| [S04 · GPUI 主线程与本地库事务](specs/04-ui-and-transactions/spec.md) | 12–14 | `0e62299c`（12）、`c36c0d8e`（13）、`7da5e47e`（14） | 13 独立 Linux：DB 133/133、Catalog 456/456；文件删除时可获取数据库锁，事务回滚不删盘。14 独立：Catalog 462/462、DB 133/133、Core 203 通过（11 原有 ignored）。六个本地库入口的事务、回滚、跨连接修订、重启加载错误与重试均有生产路径测试。12：同一块被锁住的真实 SQLite 库中，点击保存旧版阻塞 1506.28 ms，心跳只能等解锁；新版 1.99 ms 即返回、解锁前已有 UI 心跳，重开库复核写入。使用相同配置与离屏 GPUI 窗口做 16 组常规 + 3 组旧配置 A/B；38 次都有实际 CPU 首次绘制。首屏前 UI 的两次完整设置、五次设置点查、两次额外软件源点查、三次偏好点查，收敛为建 UI 前一次完整设置和一次偏好批读；建 UI 至首画间的前台 SQL 为零。常规样本首画中位 304.32→282.35 ms，尾部波动大；剔除离线夹具后中位 42.14→46.79 ms，不能宣称稳定提升帧率或原生首画速度。冻结候选 GPUI 458 通过、0 失败、3 已有 ignored、仅 3 个本机 socket 被过滤；架构 24/24、格式通过。 |
| [S05 · Tauri 订阅、图标与首屏](specs/05-tauri-render/spec.md) | 15–18 | `e877ed7b`（15）、`de2a1ea2`（16）、`1dfa8095`（17）、`9504116a`（18） | 十次等间隔 200 ms 的下载或更新推送，3 轮中 App、Sidebar 重渲染各 10→0，目标进度条仍各更新 10 次。在相同 Chromium Demo 中，20 个图标仍全部出现，既不更改五个目录数组，也不触发根组件或侧栏重绘；五次实际按键不再使根组件连续提交五个查询，只在停顿后提交最终词一次。干净单票前端 172 文件、1871/1871，两种构建均通过；非真实 Tauri WebView。16：相同的图标通知原先唤醒 49 个无关订阅，修复后为 0；可见区的预加载/行任务峰值从 40 降为 8/4，20 个目标图标都返回。单票前端 1898/1898，两种构建通过。17：Chromium 156 上，两个真实延迟到达的 256×192 PNG 各使旧版阅读位置偏移 176 px，选区 `[2,10]` 丢失；修复后两次偏移均 0，选区和节点保持，用户开始滚动后不会被强拉回。重复的索引查询从 509,994／32,391 降为预建后 0／0；48 项缓存有界。单票前端 1904/1904，两种构建通过。18：独立树前端 1893/1893；含 16/17 的最终组合 176 文件、1915/1915。旧冷路由导入真实耗时曾达 1208 ms，测试在真实侧栏 focus 预热后等待模块就绪，未延长断言时限；另测慢导入正反例。相同离屏 Chromium、冷配置、回环、实际首页首卡，前后各 3 次：稳定版发布资产 + 注入 Demo IPC（不是原生）由 1,094,133 降到 822,940 字节，减 24.79%；Demo 1,500,107→1,237,403 字节，减 17.51%。四次绑定同源的构建通过；未达到建议的 40%，也没有声称 GPU 或原生 WebView 提速。 |
| [S06 · GPUI 目录索引、图像与离屏视图](specs/06-gpui-render/spec.md) | 19–21 | — | — |
| [S07 · 启动聚合、视图取消与稳定版自更新](specs/07-shared-capabilities/spec.md) | 22–25 | — | — |
| [S08 · 共享资源、领域规则与长列表](specs/08-shared-models/spec.md) | 26–28 | — | — |
| [S09 · 数据库、目录与事件性能评估](specs/09-performance-evaluation/spec.md) | 29–30 | — | — |
| [S10 · HTTP 连接池、重试与请求合并](specs/10-http-requests/spec.md) | 31–33 | `1095f2c3`（31）、`ec01f3a8`（32） | 31：六次交替超时请求的 TCP 连接 6→1；20 个并发传输错误，系统代理探测 20→1，三轮一致。Net 132 通过，Desktop 376 通过（4 已有 ignored），趋势 18 通过。32：同一回环慢响应，80 ms 总预算三轮在 81、83、82 ms 中止；无 Content-Length 的 1 MiB 响应，三轮均在读取时拒绝超过 64 KiB 的正文。Net 137/137、Catalog 462/462；安装包仍沿用独立流式下载。33 待签收。 |
| [S11 · 任务关停、实例隔离与缓存维护](specs/11-runtime-lifecycle/spec.md) | 34–37 | — | — |
| [S12 · 本地资产协议、色调与分页缓存](specs/12-assets-and-caches/spec.md) | 38–41 | `f89e0ab1`（38）、`06b71b07`（前端 CSP 守卫） | 366 张同图、31 轮：IPC JSON 24,099,271→23,059 字节，构造中位 177.305→1.923 ms；冷开图片的 18,066,858 字节另计，非端到端页面性能。Tauri 实际 crate 本地协议 7/7，架构 15/15，Tauri 包编译/严格 Clippy/格式通过。Linux 裸宿主包归属不可证，原全部测试 exit 101；同一批测试二进制在私有真实 dpkg 数据库 17/17。前端旧 CSP 守卫在合并树误拒本地图标，保留该红测；修正后 9 文件 64/64，两个本地图标来源只允许在 img-src，放进 connect-src 的冻结配置负控按预期被拒；TypeScript 编译通过。未跑三平台原生 WebView，39–41 未签收。 |
| [S13 · 安装恢复、扫描与错误分类](specs/13-installer-reliability/spec.md) | 42–45 | `bf8c785b`（42）、`f29e2a42`（43）、`4ce7f99a`（44） | 42：真实第二 SQLite 连接写入冲突后恢复可运行旧版；四个 SIGKILL 时点、受阻回滚和重复重启验证通过。Desktop 安装 354 通过（4 既有忽略）、Core 安装 E2E 59 通过（11 既有忽略）、DB 133/133；Windows GNU 含测试交叉编译通过，不代表 Windows/macOS 原生。43：52 MiB AppImage、含 32 个子目录的 ZIP 夹具（含 8 MiB 文件）在原版大文件校验时阻塞单线程 Tokio；修复后 22 次真实校验期间均能响应心跳。未宣称哈希本身更快。Desktop 安装 358 通过、Core 211 通过；Windows GNU 含测试交叉编译。44：Linux scanner 78 通过，3 个既有 ignored，0 filtered。Windows GNU `cargo check --locked -p yezi-scanner --all-targets --target x86_64-pc-windows-gnu` 通过，未在 Windows 上运行。 |
| [S14 · 按实测启用的核心重构](specs/14-conditional-rollout/spec.md) | 46–48 | — | — |

## 运行环境与基线

- 改动前：Linux / Rust 1.100.1 / pnpm 10.33.0。原始提交 `78bd06c8` 的 Tauri TypeScript 类型检查通过；Vitest 单 worker 170 文件、1,856 个用例全部通过。仓库未定义 `pnpm test` 脚本，实际执行包内 Vitest。
- 原始 Demo 冷启动：Chromium 156 新配置目录、回环 HTTP，三次均加载 11 个 JS（1,340,065 字节）与 2 个 CSS（147,389 字节）。10 次、每次间隔 200 ms 的下载进度或更新进度均导致 App、Sidebar 各 10 次渲染；抽查的四张 AppCard 合计 0 次。浏览器中的稳定版门禁页不代表原生 WebView。
- 此云环境的私有 AF_UNIX 监听返回 EPERM；普通/获准隔离运行的 Xorg/dummy 均无法创建监听。尚无原生 GPUI 帧时、滚动或窗口峰值内存实测。GPUI/全工作区测试只应用本地覆盖文件规定的三项 socket 过滤，其他机器和 CI 不修改。

## 条件实施结论

按[启用条件](executor.md#gates)从评估工单引用最新结论。未测、实测保留、已采用但尚未验收须分别记录。

| 项目 | 评估 | 条件工单 | 结论与复测证据 |
|---|---|---|---|
| 数据库连接池 | [29](specs/09-performance-evaluation/issues/29-db-concurrency-evaluation.md) | [46](specs/14-conditional-rollout/issues/46-dbpool-rollout.md) | — |
| 目录快照 | [30](specs/09-performance-evaluation/issues/30-event-and-catalog-evaluation.md) | [47](specs/14-conditional-rollout/issues/47-catalog-snapshot.md) | — |
| 事件总线 | [30](specs/09-performance-evaluation/issues/30-event-and-catalog-evaluation.md) | [48](specs/14-conditional-rollout/issues/48-eventhub-optimization.md) | — |

## 最终候选

记录候选 SHA、构建模式、平台、执行命令、通过与跳过项、性能对照以及仍需验证的行为。隔离测试和目标平台实测分别记录。
