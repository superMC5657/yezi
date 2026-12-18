# 049 · 共享核心与双壳优化执行计划

**执行本文件即执行整个 049。** 首次从 [S01 的工单 01](specs/01-core-entry/issues/01-facade-and-tauri-io.md) 开始，按下表连续推进至 S14。中断后按[续做与提交](#run)恢复。用户指定局部范围时只执行指定部分。

[共同约束](#contract) · [条件实施](#gates) · [测量方法](#measure) · [验证命令](#test-commands) · [结束条件](#release) · [验收记录](verification.md)

目标是让 Tauri 稳定版与 GPUI 预览版共享可靠的状态和业务行为，在慢磁盘、网络延迟、快速切页和长会话下保持响应。基线为 `712eed82`。工单中的行号、调用数和耗时估计用于复现，实际开工以当前代码与测量为准。

## 执行顺序

工单沿用全局编号。S01–S13 包含 43 张实施工单和 2 张评估工单。S14 包含 3 张条件工单。每份分规格列出工单和直接前置，工单内可跳转直接后续。审计来源中的 049、050 分别指后端与双壳原始编号，不参与调度。

| 顺序与分规格 | 工单 | 交付结果 |
|---|---|---|
| [S01 · 共享门面与事件恢复](specs/01-core-entry/spec.md) | 01–03 | 双壳通过同一入口读取安装状态，事件滞后后能恢复最新会话与更新列表。 |
| [S02 · 交互对齐、短超时与启动维护](specs/02-shell-correctness/spec.md) | 04–07 | 空筛选、卸载审阅和投稿时间行为一致，短探测不会拖慢启动。 |
| [S03 · 旧库迁移、查询与推荐](specs/03-sqlite-queries/spec.md) | 08–11 | 旧库升级可重试，批量查询减少重复读，推荐排序和理由保持一致。 |
| [S04 · GPUI 主线程与本地库事务](specs/04-ui-and-transactions/spec.md) | 12–14 | 快速改设置后能保存最后一次选择，文件操作不延长数据库事务。 |
| [S05 · Tauri 订阅、图标与首屏](specs/05-tauri-render/spec.md) | 15–18 | 进度更新只触发相关控件渲染，README 补图不丢选区，首屏加载量可测。 |
| [S06 · GPUI 目录索引、图像与离屏视图](specs/06-gpui-render/spec.md) | 19–21 | 滚动列表时不重建全目录，图标受解码预算约束，离屏视图停止无效刷新。 |
| [S07 · 启动聚合、视图取消与稳定版自更新](specs/07-shared-capabilities/spec.md) | 22–25 | 双壳一次接入启动快照和批量回填，关闭视图不影响其他调用者。 |
| [S08 · 共享资源、领域规则与长列表](specs/08-shared-models/spec.md) | 26–28 | 两壳显示一致的文案和资产顺序，长列表保留键盘操作与分页行为。 |
| [S09 · 数据库、目录与事件性能评估](specs/09-performance-evaluation/spec.md) | 29–30 | 分别决定数据库连接池、目录快照和事件优化是否值得进入生产。 |
| [S10 · HTTP 连接池、重试与请求合并](specs/10-http-requests/spec.md) | 31–33 | 同类请求复用连接，传输失败后保留代理、鉴权和超时边界。 |
| [S11 · 任务关停、实例隔离与缓存维护](specs/11-runtime-lifecycle/spec.md) | 34–37 | 长会话控制后台并发，事件恢复能读到尚未写库的最新配额。 |
| [S12 · 本地资产协议、色调与分页缓存](specs/12-assets-and-caches/spec.md) | 38–41 | 本地图片按受限路径提供，双壳共享图标色调和按账号隔离的分页缓存。 |
| [S13 · 安装恢复、扫描与错误分类](specs/13-installer-reliability/spec.md) | 42–45 | 安装切换失败后仍能确认可用版本，异常路径与错误类别在两壳保持一致。 |
| [S14 · 按实测启用的核心重构](specs/14-conditional-rollout/spec.md) | 46–48 | 逐项复核三项采用条件，只交付仍有独立收益的改造。 |

<a id="run"></a>

## 续做与提交

1. 核对分支、HEAD、用户修改与最近验收记录。按全局编号递增选择未完成且 `Blocked by` 均为 `resolved` 的工单。`none` 表示无依赖。跨阶段依赖也按此检查。状态、验收清单及 `## Comments` 是进度依据。
2. 只展开[共同约束](#contract)、当前分规格、对应工单与需要核实的前置证据。检查当前实现，先复现或记录基线，再做最小改动。前置已满足的工作直接验证，不重新实现。双壳改动先测核心，再测两端成功、失败、延迟、取消与乱序。
3. 每张票记录环境、命令、结果、指标、决策和缺项。逐项勾选有证据的验收项，相关测试全绿才标 `resolved`。遇平台限制记录未验证内容与复测命令，保留未完成状态并继续独立工作。不得把未通过说成通过。
4. 每份分规格通过定向测试和工作区检查后单独提交，25 独立提交。按需把不互相依赖的已通过变更分开提交，不夹带用户改动。实现 SHA 记入工单，随下一次提交或最终记录提交保存。后续契约变化须重跑受影响工单，失效的勾选撤销并恢复 `ready-for-agent`。条件未满足的工单恢复 `needs-triage`。按直接后续链接检查受影响的下游证据。
5. 交付时汇总完成、实测保留、暂缓及阻塞项，列出提交 SHA 和复测数据。遵守 [工作流覆盖规则](../../AGENTS.md)，实施测试通过并提交后停止，不自动审查、派生审查代理、推送或合并。

按整个计划一次推进，每份分规格完成验证、记录和提交后直接进入下一份，无需逐阶段确认。

<a id="contract"></a>

## 共同约束

[领域约定](../../CONTEXT.md) · [分层决策](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md) · [工单规范](../../docs/agents/issue-tracker.md)

| 共享能力 | 唯一实现位置与责任 | 双壳必须验证 |
|---|---|---|
| 入口与异步 | 01 统一 Core 门面并在同次迁移隔离 Tauri 阻塞段，03 守卫。12 处理 GPUI 调度。异步门面直接 await，遗留同步段只卸载一次 | 慢库和慢文件不阻塞 UI。设置有序写、失败回滚，关闭前保存最新窗口尺寸 |
| 事件与快照 | 02 统一订阅游标和滞后恢复，22 复用同一字段读取规则，36 只扩展配额持久化 | 成功空值能清除，读取失败保留旧值。会话切换、快照迟到和补发不能回退状态 |
| 启动与维护 | 07 唯一延迟维护入口，34 托管，37 扩展周期。12 提供首帧最小配置，22 聚合异步数据并接通两壳 | 不重复拉取身份或设置。首帧不等网络。禁用后台任务时不启动维护 |
| 数据与目录 | 08 管迁移链，09 负责 DAO，13 分离文件操作，14 发布已提交修订号。19 只缓存视图索引 | 升级失败可重试。提交后才发布。回滚不污染目录、库存或索引。禁止在 DB 事务中扫描文件、哈希、删盘或联网 |
| 任务与缓存 | 24 取消视图自身读取，33 合并请求，34 管运行时退出。35 隔离实例，41 统一私有缓存失效 | 关闭一个视图不影响其他等待者。不可随视图丢弃安装、卸载和持久写入。登出后旧结果不能回填 |
| 资产 | 20 限制 GPUI 解码，38–39 负责 Tauri 协议，40 在核心计算色调并单独升级元数据 | 老库、Demo、缺失色调及同路径内容更新均可用。持久层远端 URL 不得混入本地协议或路径 |
| 可靠性 | 25 独立验证两条发布通道，42–44 保护安装、卸载与扫描。保持 047、048 的证明、授权和恢复规则 | 失败、取消、重启、并发修订冲突与不确定盘点均可恢复，未完成或被引用的记录不得裁剪 |

### 分层与兼容

- 遵守 [AGENTS.md](../../AGENTS.md) 和 ADR-0037。先追踪两壳入口至 Core。共享获取、缓存、校验和生命周期只在分层 crates 实现，双壳只处理展示、交互和视图状态。以 Tauri 行为为基线，任何提升用两壳正反例证明无损。
- `yezi-model` 保持纯计算。`yezi-db` 不依赖 Tokio、HTTP、`yezi-net` 或桌面模块。`yezi-net` 不依赖数据库或桌面模块。禁止后端按壳分叉。两壳只通过 `yezi-core`，不直连子 crate、SQLite 或 HTTP。Tauri Rust 桥保持 [现有文件白名单](../../crates/yezi-core/tests/architecture_guards.rs)。
- 保留命令名、错误显示、现有事件和 DTO 兼容性。请求键 camelCase，响应和事件字段 snake_case。新增能力同步注册、类型与 Demo mock。视图不直调 `api/client`。遵循 [计数规范](../../docs/guides/count-display.md) 和 D4 样式。共享资源按仓库约定存放。
- 数据库和目录实现可独立替换。01–45 均须能在当前锁模型下独立验收，不得假定存在 DbPool、ArcSwap 或原子事件标记。条件实施时保留门面与双壳交互契约。

<a id="gates"></a>

## 条件实施

29 和 30 是评估工单，交付测量与结论即可。没有足够收益时记录 `keep`，不强制更换技术。三项判断互相独立。

| 评估证据 | 启用标记 | 实施 |
|---|---|---|
| [29](specs/09-performance-evaluation/issues/29-db-concurrency-evaluation.md) | `DbPool: adopt` | [46](specs/14-conditional-rollout/issues/46-dbpool-rollout.md) |
| [30](specs/09-performance-evaluation/issues/30-event-and-catalog-evaluation.md) | `Catalog: adopt` | [47](specs/14-conditional-rollout/issues/47-catalog-snapshot.md) |
| [30](specs/09-performance-evaluation/issues/30-event-and-catalog-evaluation.md) | `EventHub: adopt` | [48](specs/14-conditional-rollout/issues/48-eventhub-optimization.md) |

- 46–48 默认 `needs-triage`。以对应评估票 Comments 最后一次明确结论为准。已通过所有直接前置且有对应 adopt 时，先用当前 HEAD 复测，再改 `ready-for-agent`。仅实施有证据的子项，其余子项明确标记不适用并写明理由。
- 复测失效时在评估工单追加新的 keep 结论与复测数据。keep 时记录原因，条件票保留 `needs-triage`，不冒充已实施。未做评估、结论缺失或 adopt 后尚未验证均须报告未完成。实测保留不阻塞其他票。[暂缓范围](#deferred)不进入调度。

<a id="measure"></a>

## 测量方法

在受影响代码首次修改前采集基线，使用同一构建模式、数据集、网络桩和设备复测，报告样本数与离散程度。性能声明必须有实测，估算值不作交付证明。

- Tauri 记录首次导航实际加载的 JS/CSS、响应字节、订阅渲染次数、身份与平台回填 IPC 次数、README 选区和滚动稳定性。Demo 与桌面分别验证。
- GPUI 用 `YEZI_FRAME_TRACE=1` 记录窗口打开、首帧、快照完成、滚动 p50/p95、超过 16.7 ms 的比例和大图工作集。验证后台阻塞、销毁及重新打开。
- Core 记录查询计划、写事务次数、锁等待、恢复顺序、HTTP 请求合并与隔离、关停排空。29 和 30 分别固定正确性要求、可接受开销与最小收益，避免用单次耗时决定上线。

<a id="test-commands"></a>

## 验证命令

工单按涉及模块执行定向命令。每份分规格运行格式、工作区编译及差异检查。S03、S06、S08、S11、S13 后和 S14 结束时跑全量，若 45 后无代码变化可复用同一结果。

```pwsh
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
git diff --check
```

```pwsh
cargo test --locked -p yezi-core --test architecture_guards
cargo test --locked -p yezi-tauri
cargo test --locked -p yezi-gpui
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --no-fail-fast
pnpm --dir apps/tauri check
pnpm --dir apps/tauri test
pnpm --dir apps/tauri build
pnpm --dir apps/tauri build:demo
```

<a id="release"></a>

## 验收与结束条件

完成条件为 01–45 全部 resolved、三项评估有明确结论、所有仍满足 adopt 的票均已通过验收，以及最终全量门禁通过。按实际交付更新 [专题索引](../README.md)。在[验收记录](verification.md)汇总受测提交、命令、三项决策与未通过项。

<a id="deferred"></a>

## 暂缓范围

以下四项保留设计与启用依据，不属于本专题的自动执行或完成条件。

| 来源 | 重新评估条件 | 实施边界与验证 |
|---|---|---|
| 049-26 | 存在非 GitHub 源功能缺口或鉴权漂移复现 | 扩展 ForgeProvider 条件请求、许可证和 README，统一 GitHub GraphQL，分别评估搜索下沉与 SQL 归位。用 GitLab/Gitea 桩测 304、401、配额及 DTO 兼容 |
| 049-28 | 压测发现同步日志阻塞或无法定位慢请求 | 评估有界异步写、退出刷新、脱敏 HttpSpan 和 trace_id。验证队列压力、丢弃策略、轮转与隐私 |
| 049-29 | 有无桌面构建需求或依赖树证实编译成本 | 单独评估 desktop 特性、Windows 绑定、plist、roxmltree 和 zip 的目标依赖。核验 cargo tree、无默认特性构建与桌面 CI |
| 049-30 | E2E 或桌面模块的增量编译耗时确为瓶颈 | 分别评估迁移安装 E2E 夹具与拆出 yezi-platform。保留 Core 重导出，核验 Windows 交接、deb 隔离脚本、CI 测试发现及 ADR-0037 |

42 不要求重写全部安装策略或限制文件行数。35 按实例串扰与生命周期证据治理，不以删除 static 数量为目标。
