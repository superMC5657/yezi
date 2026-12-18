# 049 · 集成验收记录

[执行计划](executor.md) · [测量方法](executor.md#measure) · [验证命令](executor.md#test-commands) · [结束条件](executor.md#release)

实施基线为 `78bd06c87d54540b2165e88e027f20af736dbdb8`（在规格所述 `712eed82` 之后，已包含 048）。只核验 049 增量。下表仅汇总受测提交与证据，`—` 表示尚无记录。工单中的 `Status`、验收清单和 `## Comments` 是进度依据。每轮复验保留前次结论，注明受测环境和未覆盖平台。

## 分规格验收

| 分规格 | 工单 | 受测提交 | 验证结果与未完成项 |
|---|---|---|---|
| [S01 · 共享门面与事件恢复](specs/01-core-entry/spec.md) | 01–03 | — | — |
| [S02 · 交互对齐、短超时与启动维护](specs/02-shell-correctness/spec.md) | 04–07 | `05020139`（04） | 04 单票干净重放：8 个测试文件 179/179；生产构建通过，26 个 JS 中无开发态 IPC 残留。不含其余工单。 |
| [S03 · 旧库迁移、查询与推荐](specs/03-sqlite-queries/spec.md) | 08–11 | `00463397`（08） | 08 在云端 Linux 执行 `cargo test --locked -p yezi-db --lib`：123/123；`cargo test --locked -p yezi-core --test tauri_upgrade_bridge`：5/5。包含旧库重开、回滚和重试，不代表原生桌面验收。 |
| [S04 · GPUI 主线程与本地库事务](specs/04-ui-and-transactions/spec.md) | 12–14 | — | — |
| [S05 · Tauri 订阅、图标与首屏](specs/05-tauri-render/spec.md) | 15–18 | — | — |
| [S06 · GPUI 目录索引、图像与离屏视图](specs/06-gpui-render/spec.md) | 19–21 | — | — |
| [S07 · 启动聚合、视图取消与稳定版自更新](specs/07-shared-capabilities/spec.md) | 22–25 | — | — |
| [S08 · 共享资源、领域规则与长列表](specs/08-shared-models/spec.md) | 26–28 | — | — |
| [S09 · 数据库、目录与事件性能评估](specs/09-performance-evaluation/spec.md) | 29–30 | — | — |
| [S10 · HTTP 连接池、重试与请求合并](specs/10-http-requests/spec.md) | 31–33 | — | — |
| [S11 · 任务关停、实例隔离与缓存维护](specs/11-runtime-lifecycle/spec.md) | 34–37 | — | — |
| [S12 · 本地资产协议、色调与分页缓存](specs/12-assets-and-caches/spec.md) | 38–41 | — | — |
| [S13 · 安装恢复、扫描与错误分类](specs/13-installer-reliability/spec.md) | 42–45 | — | — |
| [S14 · 按实测启用的核心重构](specs/14-conditional-rollout/spec.md) | 46–48 | — | — |

## 条件实施结论

按[启用条件](executor.md#gates)从评估工单引用最新结论。未测、实测保留、已采用但尚未验收须分别记录。

| 项目 | 评估 | 条件工单 | 结论与复测证据 |
|---|---|---|---|
| 数据库连接池 | [29](specs/09-performance-evaluation/issues/29-db-concurrency-evaluation.md) | [46](specs/14-conditional-rollout/issues/46-dbpool-rollout.md) | — |
| 目录快照 | [30](specs/09-performance-evaluation/issues/30-event-and-catalog-evaluation.md) | [47](specs/14-conditional-rollout/issues/47-catalog-snapshot.md) | — |
| 事件总线 | [30](specs/09-performance-evaluation/issues/30-event-and-catalog-evaluation.md) | [48](specs/14-conditional-rollout/issues/48-eventhub-optimization.md) | — |

## 最终候选

记录候选 SHA、构建模式、平台、执行命令、通过与跳过项、性能对照以及仍需验证的行为。隔离测试和目标平台实测分别记录。
