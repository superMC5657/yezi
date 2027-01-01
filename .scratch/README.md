# YeZi Feature Specs & Issue Tracker 目录索引

| 规划规格 | 状态与依赖 |
| --- | --- |
| [Android · 叶子移动客户端](./android-client/spec.md) | 01–09 已实施，正式发布受阻 · 22 个主步骤 + 09A、77 张工单 · [下一步 09A](./android-09a-platform/spec.md) · [功能对照](./android-client/coverage.md) · [08 首版候选](./android-08-release/spec.md) · [22 全功能验收](./android-22-parity/spec.md) |
| [052 · GitHub 源码仓与安装包发布仓分离](./052-github-release-repo/spec.md) | 已实施 · [自动化验收与未执行项](./052-github-release-repo/acceptance.md) |
| [053 · 广场第一阶段 · 作品发现与讨论体验优化](./053-launchpad-creation/spec.md) | 已实施 · [本地验收与未执行项](./053-launchpad-creation/acceptance.md) |
| [054 · 广场第二阶段 · 实时交流](./054-launchpad-chat/spec.md) | 服务方案、预算和试点规模待评审，须先通过[第一阶段验收](./053-launchpad-creation/issues/05-discovery.md) |
| [055 · 独立插件子系统与共享 Bun 宿主](./055-plugin-runtime/spec.md) | 已实施 · [Windows x64 双端基线](./055-plugin-runtime/acceptance.md) |
| [056 · 官方插件、离线发现与 Magpie](./056-text-plugins/spec.md) | [Windows x64 验收通过](./056-text-plugins/acceptance.md) · 两款随附插件直接使用 SDK v2 |
| [057 · 第三方插件市场与独立发布](./057-plugin-market/spec.md) | 依赖 056-06、060-06 与 060-07 · 仅验收本机签名测试源 |
| [058 · Release 构建资产匹配](./058-release-asset-matching/spec.md) | 已实施 · [真实样本与回放验收](./058-release-asset-matching/acceptance.md) |
| [060 · 叶子插件开放 API](./060-plugin-api/spec.md) | [阶段验收](./060-plugin-api/acceptance.md) · 正文 API → 056 → 公开目录 → 执行边界评估 |
| [061 · 插件页与就地使用](./061-plugin-surface/spec.md) | 已实施，推荐横幅待正式市场上线 · [验收与未执行项](./061-plugin-surface/acceptance.md) · [可点击原型](./061-plugin-surface/prototype.html) |

**部分验收：40/48；原生及条件项见记录，未发布** · [049 共享核心与双壳优化执行计划](./049-core-and-dual-shell-optimization/executor.md) · [分规格](./049-core-and-dual-shell-optimization/specs/) · [验收记录](./049-core-and-dual-shell-optimization/verification.md)

> 本目录为 YeZi（原名 ZStore）项目的本地需求工单与技术规格索引（遵循 [`docs/agents/issue-tracker.md`](../docs/agents/issue-tracker.md) 与 [`AGENTS.md`](../AGENTS.md)），按执行时序汇总 **45 个特性与治理专题**及其演进取舍，另含 **GPUI 原生桌面迁移专题（6 组 + 复审）** 与 **`v0.2.7` 跨分支同步专题（`gpui-sync-01..05`）**。

---

## 目录规范约定

- **单个特性对应单一目录**：`.scratch/<NNN>-<feature-slug>/`（按执行时序三位数字编号前缀 `001` 递增）
- **Android 专题**：[总规格](./android-client/spec.md) 汇总 `.scratch/android-<NN>-<slug>/` 中按步骤编号的分规格。每步工单在本目录的 `issues/` 下从 `01` 编号。
- **核心规格文档**：`.scratch/<NNN>-<feature-slug>/spec.md`（或 `SPEC.md` / `plan.md`）
- **原子工单拆解**：`.scratch/<NNN>-<feature-slug>/issues/<NN>-<slug>.md`（从 `01` 递增编号）
- **工单状态流转**：工单头部通过 `Status:` 标注状态（`needs-triage` → `ready` → `claimed` → `resolved`），遵循 [`docs/agents/triage-labels.md`](../docs/agents/triage-labels.md)
- **现状真相优先**：现行系统边界与领域定义以 [`CONTEXT.md`](../CONTEXT.md) 及 [`docs/adr/`](../docs/adr/) 为准；各专题的废弃、取代与裁撤取舍见下文「架构演进与取舍清单」。

---

## 执行时序全景速查表 (Master Execution Timeline)

| 顺序标识 | 研发阶段 (Phase) | Spec 目录 (Slug) | 专题 / 特性名称 | 落地时间 | 核心 Commit | 关联决策 (ADR) | 状态 |
| :---: | :--- | :--- | :--- | :---: | :---: | :---: | :---: |
| **#01** | Phase 1: MVP 体系 | [`001-feature-mvp`](./001-feature-mvp/spec.md) | MVP 跨平台开源应用商店主体脚手架 | 2026-09-04 | `b9a5b82` | ADR-0001 ~ 0005 | 6 / 6 Resolved |
| **#02** | Phase 1: MVP 体系 | [`002-feature-multi-forge`](./002-feature-multi-forge/spec.md) | 多托管源生态拓展 | 2026-09-04 | `d8999bc` | ADR-0006 | 4 / 4 Resolved |
| **#03** | Phase 1: MVP 体系 | [`003-feature-app-import`](./003-feature-app-import/spec.md) | 系统存量开源软件扫描与纳管（匹配已由 #28 取代） | 2026-09-04 | `008596c` | ADR-0009 | 3 / 3 Resolved |
| **#04** | Phase 1: MVP 体系 | [`004-feature-update-ctrl`](./004-feature-update-ctrl/spec.md) | 细粒度版本更新控制与校验（见取舍备注） | 2026-09-04 | `9caefc9` | ADR-0004 | 3 / 3 Resolved |
| **#05** | Phase 1: MVP 体系 | [`005-feature-dev-ecosystem`](./005-feature-dev-ecosystem/spec.md) | 开发者画像与生态互动 | 2026-09-04 | `473a1c2` | ADR-0003 | 4 / 4 Resolved |
| **#06** | Phase 1: MVP 体系 | [`006-feature-deep-link`](./006-feature-deep-link/spec.md) | 系统协议唤起与多端原生引擎（见取舍备注） | 2026-09-04 | `8ff2772` | ADR-0001, 0004 | 3 / 3 Resolved |
| **#07** | Phase 1: MVP 体系 | [`007-code-review-2026-09-20`](./007-code-review-2026-09-20/code-review-report.md) | 全项目双轴代码审查与早期门禁治理 | 2026-09-20 | `de9762b` | ADR-0010 | 报告归档 |
| **#08** | Phase 2: 趋势与图标 | [`008-feature-trends-board`](./008-feature-trends-board/spec.md) | 开源趋势榜单与 L2 缓存治理（抓源已迁至后端） | 2026-10-04 | `1b0bbe8` | ADR-0011, 0014 | 6 / 6 Resolved |
| **#09** | Phase 2: 趋势与图标 | [`009-icon-fix`](./009-icon-fix/spec.md) | 本地图标缓存优先与打包图标退役（已由 #15/#24 演进取代） | 2026-10-10 | `a52a1d3` | ADR-0015 | 5 / 5 Resolved |
| **#10** | Phase 2: 趋势与图标 | [`010-pending-apps`](./010-pending-apps/SPEC.md) | 待收录应用生命周期管理与草稿流（批量 PR 已裁撤） | 2026-10-11 | `084156e` | ADR-0017 | 5 / 5 Resolved |
| **#11** | Phase 2: 趋势与图标 | [`011-architecture-deepening`](./011-architecture-deepening/plan.md) | 架构深度治理计划（核心深模块与规范标识） | 2026-10-11 | `fd70c4b` | ADR-0006, 0010 | 14 / 14 Resolved |
| **#12** | Phase 2: 趋势与图标 | [`012-code-review-2026-10-21`](./012-code-review-2026-10-21/execution-plan.md) | 10-21 深度代码审计与工单体系入库 | 2026-10-21 | `68bb2ff` | ADR-0018, 0020 | 48 / 48 Resolved |
| **#13** | Phase 3: 性能与缓存 | [`013-icon-l3-discovery-fix`](./013-icon-l3-discovery-fix/spec.md) | 富卡与详情页 L1~L4 图标探测一致性 | 2026-11-08 | `7f8f8a6` | ADR-0010, 0015 | 4 / 4 Resolved |
| **#14** | Phase 3: 性能与缓存 | [`014-perf-and-cache-hardening`](./014-perf-and-cache-hardening/spec.md) | 全链路性能治理与 HTTP/目录缓存加固 | 2026-11-10 | `e482f20` | ADR-0007, 0012 | 5 / 5 Resolved |
| **#15** | Phase 3: 性能与缓存 | [`015-icon-and-cache-local-first`](./015-icon-and-cache-local-first/spec.md) | 图标与富卡本地缓存优先及写透 | 2026-11-11 | `f80b164` | ADR-0003, 0019 | 6 / 6 Resolved |
| **#16** | Phase 3: 性能与缓存 | [`016-catalog-db-refactor`](./016-catalog-db-refactor/spec.md) | Catalog 清单与 SQLite 分层架构规范 | 2026-11-12 | `b76e1f7` | ADR-0017 | 规范已落地 |
| **#17** | Phase 3: 性能与缓存 | [`017-module-deepening`](./017-module-deepening/spec.md) | 全仓模块合并加深与浅层碎片清理 | 2026-11-12 | `675542e` | ADR-0004, 0018 | 9 / 9 Resolved |
| **#18** | Phase 3: 性能与缓存 | [`018-manage-ui-redesign`](./018-manage-ui-redesign/spec.md) | 管理中心（已安装 & 更新）UI 重设计 | 2026-11-12 | `92b3fe5` | ADR-0022 | 5 / 5 Resolved |
| **#19** | Phase 3: 性能与缓存 | [`019-button-size-and-inverted-icon-parity`](./019-button-size-and-inverted-icon-parity/spec.md) | 同级按钮尺寸统一与反色图标光学对齐 | 2026-11-13 | `d59aa1d` | — | 6 / 6 Resolved |
| **#20** | Phase 4: 本地推荐 | [`020-feature-local-affinity-recommendation`](./020-feature-local-affinity-recommendation/spec.md) | 本地用户画像与动态推荐一期（算法已由 #23 取代） | 2026-11-13 | `d5e9cd2` | ADR-0013 | 6 / 6 Resolved |
| **#21** | Phase 4: 本地推荐 | [`021-feature-featured-page-redesign`](./021-feature-featured-page-redesign/spec.md) | 精选页重设计（可解释的本地推荐货架） | 2026-11-14 | `94f9f68` | ADR-0023 | 10 / 10 Resolved |
| **#22** | Phase 4: 本地推荐 | [`022-feature-detail-homepage`](./022-feature-detail-homepage/spec.md) | 应用详情官方主页展示与单色视觉统一 | 2026-11-14 | `43515cd` | ADR-0001, 0010 | 3 / 3 Resolved |
| **#23** | Phase 4: 本地推荐 | [`023-affinity-algorithm-v2`](./023-affinity-algorithm-v2/spec.md) | 本地推荐算法二期（双源融合与货架轮换） | 2026-11-14 | `1943942` | ADR-0023, 0024 | 8 / 8 Resolved |
| **#24** | Phase 5: 管道收敛 | [`024-outbound-proxy-and-asset-convergence`](./024-outbound-proxy-and-asset-convergence/spec.md) | 系统代理动态感知与远端资产缓存收敛 | 2026-11-14 | `a4e7104` | ADR-0025 | 6 / 6 Resolved |
| **#25** | Phase 5: 管道收敛 | [`025-richcard-cache-and-pipeline-convergence`](./025-richcard-cache-and-pipeline-convergence/spec.md) | 搜索、Star 与趋势富卡缓存收敛（存储形态由 #26 演进） | 2026-11-15 | `3967910` | ADR-0026 | 6 / 6 Resolved |
| **#26** | Phase 5: 管道收敛 | [`026-unified-repo-card-and-index-caches`](./026-unified-repo-card-and-index-caches/spec.md) | 独立单仓富卡表与列表瘦索引水合 | 2026-11-15 | `b035d5d` | ADR-0027 | 6 / 6 Resolved |
| **#27** | Phase 5: 管道收敛 | [`027-view-counts-and-filter-consistency`](./027-view-counts-and-filter-consistency/spec.md) | 多视图数量显示与筛选口径全局对齐 | 2026-11-15 | `efbae62` | ADR-0021, 0022 | 6 / 6 Resolved |
| **#28** | Phase 6: 匹配与广场 | [`028-local-app-matcher-v2`](./028-local-app-matcher-v2/spec.md) | 存量应用匹配引擎 v2（倒排索引与边界打分） | 2026-11-16 | `b18fb19` | ADR-0028 | 5 / 5 Resolved |
| **#29** | Phase 6: 匹配与广场 | [`029-feature-launchpad`](./029-feature-launchpad/spec.md) | 开源广场（Launchpad）新品发现与社交互动 | 2026-11-16 | `537afed` | ADR-0029 | 8 / 8 Resolved |
| **#30** | Phase 7: 底座与优化 | [`030-unified-modal-shell`](./030-unified-modal-shell/spec.md) | 全站统一弹窗底座与语义层级规范 (`ModalShell`) | 2026-11-17 | `aef5439` | — | 2 / 2 Resolved |
| **#31** | Phase 7: 底座与优化 | [`031-backend-security-leaks-and-correctness`](./031-backend-security-leaks-and-correctness/spec.md) | 后端专题一：安装器安全、异步泄漏与规则健壮性 | 2026-11-17 | `430e222` | ADR-0004, 0028 | 3 / 3 Resolved |
| **#32** | Phase 7: 底座与优化 | [`032-backend-asset-icon-io-and-http-resilience`](./032-backend-asset-icon-io-and-http-resilience/spec.md) | 后端专题二：资产/图标缓存治理与 HTTP 重试收敛 | 2026-11-17 | `8e1fde2` | ADR-0012, 0025 | 3 / 3 Resolved |
| **#33** | Phase 7: 底座与优化 | [`033-backend-catalog-index-and-affinity-cache`](./033-backend-catalog-index-and-affinity-cache/spec.md) | 后端专题三：`CatalogService` 索引与画像预计算 | 2026-11-18 | `867a5d4` | ADR-0010, 0024 | 3 / 3 Resolved |
| **#34** | Phase 7: 底座与优化 | [`034-backend-sqlite-batching-and-async-offload`](./034-backend-sqlite-batching-and-async-offload/spec.md) | 后端专题四：SQLite 批量读写、`prepare_cached` 复用与阻塞 IO 异步卸载 | 2026-11-18 | `67f053e` | ADR-0003, 0027 | 3 / 3 Resolved |
| **#35** | Phase 7: 底座与优化 | [`035-backend-contract-consistency-and-hygiene`](./035-backend-contract-consistency-and-hygiene/spec.md) | 后端专题五：元数据校验、端点 SSOT 与构建卫生 | 2026-11-18 | `a5fb3b8` | ADR-0010, 0018 | 2 / 2 Resolved |
| **#36** | Phase 7: 底座与优化 | [`036-richcard-pipeline-optimization`](./036-richcard-pipeline-optimization/spec.md) | 在线搜索 / 趋势榜 / Star 富卡链路收敛与缓存治理 | 2026-11-20 | `b9a3137` | ADR-0011, 0015, 0027 | 5 / 5 Resolved |
| **#37** | Phase 8: 发现深化与生态工具 | [`037-feature-launchpad-preflight-and-badges`](./037-feature-launchpad-preflight-and-badges/spec.md) | 开源广场应用内投稿预检向导与 README 徽章生成器 | 2026-11-20 | `db74261` | ADR-0018, 0029 | 4 / 4 Resolved |
| **#38** | Phase 8: 发现深化与生态工具 | [`038-feature-shareable-collections`](./038-feature-shareable-collections/spec.md) | 可分享应用合集深链（`yezi://collection`）与批量预览安装 | 2026-11-20 | `02dba03` | ADR-0001, 0004, 0010 | 4 / 4 Resolved |
| **#39** | Phase 8: 发现深化与生态工具 | [`039-feature-similar-and-alternatives`](./039-feature-similar-and-alternatives/spec.md) | 商业软件「开源平替」搜索增强与详情页「相似开源项目」推荐 | 2026-11-20 | `f41772f` | ADR-0023, 0024, 0030 | 4 / 4 Resolved |
| **#40** | Phase 8: 发现深化与生态工具 | [`040-module-deepening-v2`](./040-module-deepening-v2/spec.md) | 全栈深模块收敛与命令层去编排化二期（`AppDetail` / `CardHydrator` / `Launchpad` / `DemoStore`） | 2026-11-22 | `b9746da` | ADR-0004, 0006, 0015, 0017, 0027, 0029 | 9 / 9 Resolved |
| **#41** | Phase 9: 全仓审计与纳管重塑 | [`041-code-review-2026-11-25`](./041-code-review-2026-11-25/spec.md) | 11-25 全仓 Swarm 审计与六轨并行修复（39 项发现 + 7 项测试缺口） | 2026-11-25 | `555a09e` | ADR-0004, 0015, 0025, 0027 | 12 / 12 Resolved |
| **#42** | Phase 9: 全仓审计与纳管重塑 | [`042-custom-scan-paths-and-node-pm`](./042-custom-scan-paths-and-node-pm/spec.md) | 自定义本地扫描路径、内置便携回扫与 Node 全局包管理器纳管 | 2026-12-01 | `b315d97` | ADR-0004, 0028, 0033 | 6 / 6 已落地（工单仍标 `ready-for-agent`） |
| **#43** | Phase 9: 全仓审计与纳管重塑 | [`043-developer-profile-redesign`](./043-developer-profile-redesign/spec.md) | 开发者主页二级视图重设计、GitHub 关注与账号权限分化 | 2026-12-04 | `ab2b0be` | ADR-0008, 0020 | 5 / 5 Resolved |
| **#44** | Phase 10: 下载管理与统一安装引擎 | [`044-my-apps-downloads-tab-and-cancel`](./044-my-apps-downloads-tab-and-cancel/spec.md) | 「我的应用」下载分页与「应用详情」协同取消下载 | 2026-12-05 | `dc3088d` | ADR-0001, 0004, 0010, 0022 | 5 / 5 Resolved |
| **#45** | Phase 10: 下载管理与统一安装引擎 | [`045-unified-installer-update-engine`](./045-unified-installer-update-engine/spec.md) | 统一跨平台安装与原位更新引擎（`src-tauri/src/installer/`） | 2026-12-06 | — | ADR-0004, 0028, 0033, 0035 | 7 / 7 已落地（工单仍标 `ready-for-agent`） |

---

## GPUI 原生迁移与 `main` `v0.2.7` 跨分支同步专题

> 总路线图见 [`gpui-migration/map.md`](./gpui-migration/map.md)，前端/后端/测试全量对照账本见 [`gpui-migration/parity-ledger.md`](./gpui-migration/parity-ledger.md)（已对标 `main` `75eb5895` / `v0.2.7`）。另：`main` 提交 `ccb0e75`（配置与日志目录统一）已直接以 `44f74c1` 合入 `gpui` 分支。
>
> 下表 GPUI 专题的代码已在 `main` 提交 `e73f7345` 以快照方式整体并入；表中 Commit 均位于原 `gpui` 分支，该分支已归档为标签 [`archive/gpui`](https://github.com/superMC5657/yezi/tree/archive/gpui)（`git log archive/gpui`）。

| 专题标识 | 阶段 | Spec 目录 | 主题说明 | 核心 Commit | 关联决策 (ADR) | 状态 |
| :---: | :--- | :--- | :--- | :---: | :---: | :---: |
| **GPUI-01** | GPUI 迁移 | [`gpui-01-core-decoupling`](./gpui-01-core-decoupling/spec.md) | 仓库瘦身、`yezi-core` 解耦、事件总线、服务门面、日志与自更新 | 见 [`map.md`](./gpui-migration/map.md) | ADR-0036 | 5 / 5 Resolved |
| **GPUI-02** | GPUI 迁移 | [`gpui-02-design-system-and-shell`](./gpui-02-design-system-and-shell/spec.md) | GPUI 能力验证、D4 主题、i18n/SVG、共享原语、Store 与壳层 | 见 [`map.md`](./gpui-migration/map.md) | ADR-0036 | 6 / 6 Resolved |
| **GPUI-03** | GPUI 迁移 | [`gpui-03-discovery-views`](./gpui-03-discovery-views/spec.md) | 精选 / 搜索 / 最新 / 分类 / 趋势 / 广场视图 | 见 [`map.md`](./gpui-migration/map.md) | ADR-0021, 0023, 0029 | 5 / 5 Resolved |
| **GPUI-04** | GPUI 迁移 | [`gpui-04-management-and-settings`](./gpui-04-management-and-settings/spec.md) | 我的应用 / 收藏关注 Star / 收录页 / 设置 6 分组 | 见 [`map.md`](./gpui-migration/map.md) | ADR-0008, 0017, 0022 | 4 / 4 Resolved |
| **GPUI-05** | GPUI 迁移 | [`gpui-05-modals-and-rich-flows`](./gpui-05-modals-and-rich-flows/spec.md) | 9 弹窗 + 安装门禁、Markdown、深链与单实例 | 见 [`map.md`](./gpui-migration/map.md) | ADR-0030, 0036 | 6 / 6 Resolved |
| **GPUI-06** | GPUI 迁移 | [`gpui-06-packaging-cutover-and-verification`](./gpui-06-packaging-cutover-and-verification/spec.md) | `xtask` 三平台打包签名、CI/CD、通道切换与升级桥 | 见 [`map.md`](./gpui-migration/map.md) | ADR-0032, 0036 | 4 / 4 Resolved |
| **GPUI-REV** | GPUI 复审 | [`gpui-review-2026-12-07`](./gpui-review-2026-12-07/execution-plan.md) | GPUI 全仓复审与 17 项代码/文档修复（工单 18 为人工实机基准） | `63f400d..9d82d1b` | ADR-0036 | 17 / 18 Resolved |
| **SYNC-01** | `v0.2.7` 同步 | [`gpui-sync-01-unified-installer-engine`](./gpui-sync-01-unified-installer-engine/spec.md) | 统一安装与原位更新引擎、`InstallMode`/`InstallScope`、PE 嗅探与 SQLite v11 | `dc2d168`, `6b44db0` | ADR-0004, 0035 | 6 / 6 Resolved |
| **SYNC-02** | `v0.2.7` 同步 | [`gpui-sync-02-config-ttl-and-size-gate`](./gpui-sync-02-config-ttl-and-size-gate/spec.md) | 用户配置模板自动生成、500KB 安装包门禁、TTL 兜底与测试解耦 | `56c3d17`, `fbd3e42` | ADR-0007, 0034 | 3 / 3 Resolved |
| **SYNC-03** | `v0.2.7` 同步 | [`gpui-sync-03-readme-cache-and-dynamic-badge-proxy`](./gpui-sync-03-readme-cache-and-dynamic-badge-proxy/spec.md) | README 缓存世代一致性、刷新竞态保护与动态徽章 Rust 短时代理 | `e831cd9`, `84149df` | ADR-0007, 0025 | 4 / 4 Resolved |
| **SYNC-04** | `v0.2.7` 同步 | [`gpui-sync-04-recommend-extraction-and-featured-ux`](./gpui-sync-04-recommend-extraction-and-featured-ux/spec.md) | `recommend/` 引擎抽离、HeroBanner 简化与设置页重选/清空兴趣方向 | `2179bfa`, `b16ee1f` | ADR-0023, 0024, 0030, 0031 | 3 / 3 Resolved |
| **SYNC-05** | `v0.2.7` 同步 | [`gpui-sync-05-governance-adr-version-and-ledger`](./gpui-sync-05-governance-adr-version-and-ledger/spec.md) | ADR-0035/0036 编号消歧、工作区对齐 `0.2.7`、账本刷新与全量回归签收 | 本次收口提交 | ADR-0035, 0036 | 3 / 3 Resolved |

---

## 阶段演进摘要

### Phase 1: MVP 雏形与基础架构构建（2026-09-04 ~ 2026-09-20）

奠定 YeZi 跨平台（Windows / Linux / macOS）开源桌面商店的骨架，确立无中心化后端（Serverless Direct API）的核心约束。

#### #01 · `001-feature-mvp`
- **定位**：MVP 跨平台应用商店主体脚手架（6 / 6 Resolved）。
- **交付**：Tauri 2 + React + TypeScript + Linear 单色矢量图标界面底座（[ADR-0001](../docs/adr/0001-tauri2-and-react-fluent-architecture.md)）、GitHub 直连与镜像管道（[ADR-0002](../docs/adr/0002-direct-github-api-and-mirror-pipeline.md)）、SQLite 持久化与 ETag 缓存（[ADR-0003](../docs/adr/0003-sqlite-persistence-and-etag-caching.md)）、流式安装器与 SHA-256 校验（[ADR-0004](../docs/adr/0004-streaming-installer-and-checksum-verification.md)）。

#### #02 · `002-feature-multi-forge`
- **定位**：多托管源生态拓展（4 / 4 Resolved）。
- **交付**：抽象 `ForgeProvider`，支持 GitHub、Codeberg、Gitea/Forgejo 与 GitLab（[ADR-0006](../docs/adr/0006-multi-forge-ecosystem-support.md)）。

#### #03 · `003-feature-app-import`
- **定位**：系统存量开源软件扫描与纳管（3 / 3 Resolved）。
- **交付**：扫描本机已装软件并匹配精选目录以接管更新；**后续匹配算法由 `#28 028-local-app-matcher-v2` 取代**。

#### #04 · `004-feature-update-ctrl`
- **定位**：细粒度版本更新控制与完整性校验（3 / 3 Resolved）。
- **交付**：`update_rules` 表支持跳过版本、锁定版本与隐藏应用。
- **取舍备注**：早期设想的 Windows WinTrust Authenticode 数字签名校验未合入生产代码，安装包完整性校验统一收敛为基于 `Checksum Manifest` 的流式 SHA-256 校验（[ADR-0004](../docs/adr/0004-streaming-installer-and-checksum-verification.md)）。

#### #05 · `005-feature-dev-ecosystem`
- **定位**：开发者画像与生态互动（4 / 4 Resolved）。
- **交付**：开发者详情弹窗、GitHub Star 清单同步与本地浏览足迹记录。

#### #06 · `006-feature-deep-link`
- **定位**：系统协议唤起与桌面跨平台安装（3 / 3 Resolved）。
- **交付**：注册 `yezi://`（原 `zstore://`）协议深链直达应用详情、安装确认与视图路由。
- **取舍备注**：早期规划的顶栏「GitHub API 速率配额胶囊（Rate Limit Pill）」已从界面退役，目前仅后端广播 `yezi://quota-updated`。

#### #07 · `007-code-review-2026-09-20`
- **定位**：早期全项目双轴代码审查与契约门禁（报告归档），规范前后端 IPC 传参约定与历史缺陷清单。

---

### Phase 2: 趋势榜单重构、图标本地化与深度审计（2026-10-04 ~ 2026-10-21）

#### #08 · `008-feature-trends-board`
- **定位**：开源趋势榜单与 L2 缓存治理（6 / 6 Resolved）。
- **交付**：覆盖 6 类榜单（`daily`、`weekly`、`monthly`、`new`、`rising`、`healthy`），确立 DoForce 聚合源豁免、L2 落盘缓存与 SWR 异步富卡水合（[ADR-0011](../docs/adr/0011-doforce-trends-aggregator-exception.md)、[ADR-0014](../docs/adr/0014-trends-l2-and-governance.md)）。
- **后续演进**：趋势抓源、解析、429 重试与 L2 `trend_board_cache` 读写已由前端下沉至 Rust 后端 `src-tauri/src/trends/`（`b3e9d3e`）。

#### #09 · `009-icon-fix`
- **定位**：本地图标缓存优先与打包图标退役（5 / 5 Resolved）。
- **交付**：移除包内捆绑的静态应用图标，建立本地缓存优先与按需探测机制。
- **演进备注**：早期 `{owner}_{repo}.png` 命名与部分探测回退逻辑后续由 `#15`、`#24` 演进为基于 URL 哈希的落盘缓存与 `app_icon_cycles` 周期管理（[ADR-0015](../docs/adr/0015-unified-icon-fetch-and-search-alignment.md)、[ADR-0025](../docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md)）。

#### #10 · `010-pending-apps`
- **定位**：待收录应用生命周期管理与草稿流（5 / 5 Resolved）。
- **交付**：本地自维护草稿、本地收录、已提交与已归档状态流（[ADR-0017](../docs/adr/0017-custom-apps-overlay.md)）。
- **取舍备注**：原规划的「批量 PR 提交（Batch PR Submit）」已裁撤并删除，收敛为单应用预填 Issue 提交至 `yezi-catalog`；该流程与 `#29` 开源广场（`yezi-launchpad`）平行共存、互不替代。

#### #11 · `011-architecture-deepening`
- **定位**：架构深度治理计划（14 / 14 Resolved）。
- **交付**：收敛图标获取、趋势聚合、AppShell、Catalog 接缝等核心深模块，并全面推行规范应用标识（[ADR-0010](../docs/adr/0010-canonical-app-identifier.md)）。

#### #12 · `012-code-review-2026-10-21`
- **定位**：深度安全与架构审计（48 / 48 Resolved），修复命令注入、路径穿越等高危问题并将 `.scratch/` 纳入 Git 版本跟踪。
- **取舍备注**：Issue 09 评估后**决定不引入 OS 级 DPAPI / Keyring**，维持令牌在本地 SQLite 的明文存储、接受风险并在导出备份时严格排除（[ADR-0020](../docs/adr/0020-token-plaintext-risk-acceptance.md)）。

---

### Phase 3: 性能加固、缓存优先与 UI 规范化（2026-11-08 ~ 2026-11-13）

#### #13 · `013-icon-l3-discovery-fix`
- **定位**：富卡与详情页 L1~L4 图标探测一致性（4 / 4 Resolved），对齐列表与详情页的图标探测和兜底行为。

#### #14 · `014-perf-and-cache-hardening`
- **定位**：全链路性能治理与 HTTP/目录缓存加固（5 / 5 Resolved），引入共享 HTTP 连接池（[ADR-0012](../docs/adr/0012-network-perf-p0-pooling-concurrency-skip.md)）与 ETag 条件请求（[ADR-0007](../docs/adr/0007-open-manifest-catalog-and-configurable-ttl-cache.md)）。

#### #15 · `015-icon-and-cache-local-first`
- **定位**：图标与富卡本地缓存优先及写透治理（6 / 6 Resolved），确立「非资产面自动拉取 + 资产面手动触发」边界（[ADR-0019](../docs/adr/0019-asset-manual-cache-and-non-asset-auto-fetch.md)）。

#### #16 · `016-catalog-db-refactor`
- **定位**：Catalog 清单与 SQLite 分层规范（已落地），将内置 `catalog.json` 定位为冷启动种子与离线兜底，确立目录与详情表分离及增量同步。

#### #17 · `017-module-deepening`
- **定位**：全仓模块合并加深与碎片清理（9 / 9 Resolved），收敛浅层胶水模块与 `App.tsx` 状态 Hook。

#### #18 · `018-manage-ui-redesign`
- **定位**：管理中心（我的应用）UI 重设计（5 / 5 Resolved），将已安装与可用更新合并为统一工作台（[ADR-0022](../docs/adr/0022-my-apps-merges-installed-and-updates.md)）。
- **后续调整**：后续精简移除了独立的「已隐藏」筛选签，隐藏规则统一在规则管理弹窗中维护。

#### #19 · `019-button-size-and-inverted-icon-parity`
- **定位**：同级按钮盒尺寸统一与反色图标光学对齐（6 / 6 Resolved）。

---

### Phase 4: 本地隐私推荐与发现页重设计（2026-11-13 ~ 2026-11-14）

#### #20 · `020-feature-local-affinity-recommendation`
- **定位**：本地用户画像与动态推荐一期（6 / 6 Resolved），落地仓库特征信号持久化与本地隐私数据看板；**推荐排序与前端打分逻辑后续由 `#21`、`#23` 取代**。

#### #21 · `021-feature-featured-page-redesign`
- **定位**：精选页重设计（10 / 10 Resolved），用后端组装的可解释推荐货架取代静态排行榜，支持负反馈并拆出独立搜索结果页（[ADR-0023](../docs/adr/0023-featured-page-explainable-local-recommendation.md)）。

#### #22 · `022-feature-detail-homepage`
- **定位**：应用详情官方主页标签展示与单色视觉统一（3 / 3 Resolved）。

#### #23 · `023-affinity-algorithm-v2`
- **定位**：本地推荐算法二期（8 / 8 Resolved），采用本地与 GitHub 双源独立归一化、中英词袋 IDF 与日期种子货架轮换（[ADR-0024](../docs/adr/0024-affinity-scoring-v2-and-shelf-sampling.md)）。

---

### Phase 5: 网络管道收敛、索引解耦与计数对齐（2026-11-14 ~ 2026-11-16）

#### #24 · `024-outbound-proxy-and-asset-convergence`
- **定位**：系统代理动态感知与远端资产缓存收敛（6 / 6 Resolved），支持运行期热切换系统代理，并将图标、插图与头像统一收口至后端缓存（[ADR-0025](../docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md)）。

#### #25 · `025-richcard-cache-and-pipeline-convergence`
- **定位**：搜索、Star 与趋势富卡缓存收敛（6 / 6 Resolved，[ADR-0026](../docs/adr/0026-search-starred-cache-and-enrich-convergence.md)）；**其中列表与富卡的存储结构由 `#26` 进一步拆分**。

#### #26 · `026-unified-repo-card-and-index-caches`
- **定位**：独立单仓富卡表与列表瘦索引水合（6 / 6 Resolved），将有序 id 列表索引与 `repo_card_cache` 实体物理分离（[ADR-0027](../docs/adr/0027-isolated-repo-card-cache-and-slim-id-list-indexes.md)）。

#### #27 · `027-view-counts-and-filter-consistency`
- **定位**：多视图数量显示与筛选口径全局对齐（6 / 6 Resolved），落地 `<CountBadge>` 规范（[`docs/guides/count-display.md`](../docs/guides/count-display.md)）与全局平台筛选一致计数。

---

### Phase 6: 智能匹配引擎与开源广场 Launchpad（2026-11-16 ~ 2026-11-17）

#### #28 · `028-local-app-matcher-v2`
- **定位**：存量应用匹配引擎 v2（5 / 5 Resolved），以内存倒排索引、边界打分与变体词守卫取代早期启发式子串匹配（[ADR-0028](../docs/adr/0028-inverted-index-and-boundary-safe-local-app-matching.md)）。

#### #29 · `029-feature-launchpad`
- **定位**：开源广场（Launchpad）新品发现与社交互动（8 / 8 Resolved），以独立数据仓 `yezi-launchpad` 与精选目录物理隔离，支持置顶推荐（商业赞助由维护者人工审核）与 GitHub Discussions 评论/顶帖（[ADR-0029](../docs/adr/0029-launchpad-social-discovery-and-isolated-manifest.md)）。

---

### Phase 7: 弹窗底座统一、后端优化与链路收敛（2026-11-17 ~ 2026-11-20）

#### #30 · `030-unified-modal-shell`
- **定位**：全站统一弹窗底座 `ModalShell` 与四级层级规范（2 / 2 Resolved）。

#### #31 · `031-backend-security-leaks-and-correctness`
- **定位**：后端专题一：安装器防注入与解压防爆限额、临时文件/挂载句柄 RAII 清理与规则错误传播（3 / 3 Resolved）。

#### #32 · `032-backend-asset-icon-io-and-http-resilience`
- **定位**：后端专题二：资产缓存复用主 DB、图标写入单飞与重试策略收敛（3 / 3 Resolved）。

#### #33 · `033-backend-catalog-index-and-affinity-cache`
- **定位**：后端专题三：`CatalogService` 哈希索引与画像 IDF 预计算（3 / 3 Resolved）。

#### #34 · `034-backend-sqlite-batching-and-async-offload`
- **定位**：后端专题四：SQLite 批量读写、`prepare_cached` 复用与阻塞 IO 异步卸载（3 / 3 Resolved）。

#### #35 · `035-backend-contract-consistency-and-hygiene`
- **定位**：后端专题五：元数据校验、端点 SSOT 与构建卫生收敛（2 / 2 Resolved）。

#### #36 · `036-richcard-pipeline-optimization`
- **定位**：在线搜索 / 趋势榜 / Star 富卡链路收敛与缓存治理（5 / 5 Resolved），抑制在线搜索补图风暴、统一请求复用与单订阅世代门控。

---

### Phase 8: 发现深化、合集分享与二期模块收敛（2026-11-20 ~ 2026-11-22）

#### #37 · `037-feature-launchpad-preflight-and-badges`
- **定位**：开源广场应用内投稿预检向导与 README 徽章生成器（4 / 4 Resolved，`db74261`），提供仓库坐标、OSI 协议、Release 产物与图标探测的本地预检与 `<LaunchpadCard>` 实时预览，并支持一键生成深链与单色 README 徽章。

#### #38 · `038-feature-shareable-collections`
- **定位**：可分享应用合集深链与批量预览安装（4 / 4 Resolved，`02dba03`、`1d17fb2`），打通 `yezi://collection?...`（原 `zstore://collection?...`）协议解析、合集预览与显式批量安装，以及「我的应用 / 收藏」清单深链与 Markdown 导出。

#### #39 · `039-feature-similar-and-alternatives`
- **定位**：商业软件「开源平替」搜索增强与详情页「相似开源项目」推荐（4 / 4 Resolved，`f41772f`），引入 `alternatives` 元数据映射与检索评分增强，并复用 `CatalogIdf` 与 `seed_similarity_with_idf` 实现详情页零网络相似应用推荐（[ADR-0030](../docs/adr/0030-similar-apps-and-alternatives-search.md)）。

#### #40 · `040-module-deepening-v2`
- **定位**：全栈深模块收敛与命令层去编排化二期（9 / 9 Resolved，`8e33087..b9746da`），把领域编排从 `commands/*` 下沉到深模块：`CatalogService` 独占精选目录与本地库事务、`installer/managed.rs` 与 `oauth::revoke_oauth_session` 分别收口已纳管应用生命周期与会话清理、`repositories/detail_service.rs` 统一 `AppDetail` / 轻量 Release 跨 `ForgeProvider` 决议与多源 `Checksum Manifest`、`repositories/card_hydrator.rs` 收敛富卡水合与写透、`icons/lanes.rs` 持有四路 `IconFetch` 世代通道、`launchpad/` 与 `forge/http.rs` 共享无令牌清单传输；前端由 `repoEnrichCache.ts` 统一富卡池与详情治愈扇出、`iconStore` 统一 L5 轮换准入、`selectors.ts` 纯化并拆出 `usePlatformFilter` / `useMyAppsState` / `useStarredFeed` / `useTrendSession`，`DemoStore` 对齐 `Local Library` / `Launchpad` 详情与隐藏规则。

---

### Phase 9: 全仓审计、扫描纳管与体验重塑（2026-11-25 ~ 2026-12-05）

#### #41 · `041-code-review-2026-11-25`
- **定位**：11-25 全仓 Swarm 深度代码审计与六轨并行修复（12 / 12 Resolved，`555a09e`、`c4208d1`）。
- **交付**：由三路只读审计与基线验证汇总结案 **39 个确认发现（`F-01`..`F-39`）** 与 **7 项高价值测试缺口**（见 [`report.md`](./041-code-review-2026-11-25/report.md) 与 [`execution-plan.md`](./041-code-review-2026-11-25/execution-plan.md)），按互斥文件所有权拆分 6 条并行修复线并零冲突合入 `main`：覆盖开发者 handle / Forge 坐标防穿越、D3 `Checksum Manifest` 强化、Star List 全分页保真、便携升级/macOS 原子回滚与 `system_import` 卸载安全、`AppDetail.is_private` 跨端隔离与 OAuth 撤回全清、`FlightGuard` 单飞/DB 锁释放、HTML 消毒与浏览器锁定、模态框层叠与计数对齐。

#### #42 · `042-custom-scan-paths-and-node-pm`
- **定位**：自定义本地扫描路径、内置便携目录回扫与 Node 全局包管理器纳管（6 / 6 已落地，`b315d97`、`bafaea7`，[ADR-0033](../docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md)；注：`.scratch/042-custom-scan-paths-and-node-pm/issues/` 下 6 个工单文件仍保留 `ready-for-agent` 状态字样）。
- **交付**：打通「系统原生源 + 内置 `portable_dir` + 零子进程 Node 全局包（`npm` / `pnpm` / `yarn` / `bun`）+ 用户 `custom_scan_dirs` 四形态目录」并行扫描管线；新增 `RepositoryCoord` / `PortableDirId` 高置信信号与 `alternative_sources` 多来源行内切换；为 Node 全局包提供公开 npm registry 优先更新检测、参数数组升级/卸载与用户主目录终端启动。
- **后续延伸**：`3875721`、`7ce4919` 补齐无静态版本源应用的 `probe_app_version` 手动 `--version` 探测、`set_app_version` 行内覆写与 `version_source`（`auto | probed | manual`）追踪。

#### #43 · `043-developer-profile-redesign`
- **定位**：开发者主页二级视图视觉与信息架构重设计及 GitHub 关注/账号权限分化（5 / 5 Resolved，`ab2b0be`、`88145fa`）。
- **交付**：重构 `DeveloperProfileModal` 为径向微光名片顶栏（含语言分布条、统计指标与离线降级条）、已收录应用精装区（由后端 `CatalogService` 零网络就地投影并补并分页遗漏应用）与可排序/搜索/过滤 Fork 的其他公开仓库列表；新增个人 `User`（REST）与组织 `Organization`（GraphQL）双通道 GitHub Follow / Unfollow；`88145fa` 进一步补充 OAuth `read:org` scope 与 OAuth / PAT 账号角色分化（[ADR-0008](../docs/adr/0008-outbound-proxy-oauth-hardening-and-settings-restructure.md)、[ADR-0020](../docs/adr/0020-token-plaintext-risk-acceptance.md)）。

---

### Phase 10: 下载管理与统一安装引擎（2026-12-05 ~ 2026-12-07）

#### #44 · `044-my-apps-downloads-tab-and-cancel`
- **定位**：「我的应用」下载分页与「应用详情」协同取消下载（5 / 5 Resolved，`dc3088d`）。
- **交付**：后端在 `AppState` 新增按规范 `app_id` 索引的 `DownloadRegistry` 与 `cancel_download` IPC，通过 `tokio::select!` + `watch::Receiver<bool>` 实现建连与流式落盘协同取消、清理 `.tmp` 文件并禁止取消触发镜像回退，移除整包总超时截断（保留建连与分片空闲超时）并在进入安装执行前发射 `state = "installing"` 边界事件；前端将 `downloadTasks` 与单订阅 `yezi://download-progress` 提升至 `useDownloadTasks` / `useInstallState`，在「我的应用」落地第 4 个筛选签「下载」（含 `DownloadTaskRow` 与 `<CountBadge>` 同源计数）并在「应用详情」提供「取消下载」按钮及 Demo / i18n 全量对齐。

#### #45 · `045-unified-installer-update-engine`
- **定位**：统一跨平台安装与原位更新引擎（7 / 7 已落地，[ADR-0035](../docs/adr/0035-unified-installer-and-inplace-update-engine.md)；注：`.scratch/045-unified-installer-update-engine/issues/` 下 7 个工单文件仍保留 `ready-for-agent`、`spec.md` 状态仍标 `Ready for Implementation`）。
- **交付**：将安装、原位更新、卸载、选包与平台适配器全量收口为单一高内聚组件 `src-tauri/src/installer/`（`engine.rs`、`plan.rs`、`inplace.rs`、`portable.rs`、`pe_sniff.rs`、`platform/{windows,macos,linux}.rs`、`uninstall.rs`），`commands/installer_*.rs` 退化为纯薄 IPC 壳；引入 `InstallMode`、`InstallScope`（SQLite Schema v10）与 `InstallLockRegistry`；落地 Windows `.exe` 双阶段分类与纯字节 PE/安装器签名嗅探、按既有布局的更新资产亲和与 Fail-Closed 拦截、Scoop/Homebrew/Flatpak/Snap/Nix 外部包管理器零网络保护、共享/专属目录安全护栏、`.yezi-manifest.json` 便携用户数据保留与外部专属目录账本式回滚，以及对 ADR-0004（Windows `PortableBinary`、Linux `rpm -U` / `AppImage` 托管原位、macOS `DMG` 降级与 `.app` 原位替换）的四项显式修订。

---

## 未单拆 `.scratch/` 专题的直接架构演进（2026-11-23 ~ 2026-12-07）

部分高内聚决策或全仓治理直接随代码与 ADR 落地，未单建 `.scratch/<NNN>-<slug>/` 目录，在此按提交时序补充索引以保持全貌连贯：

- **关键词优先相似度与按访问轮换（`42648e9`，[ADR-0031](../docs/adr/0031-keyword-first-similarity-and-visit-seed-rotation.md)）**：修订 ADR-0024 与 ADR-0030，以策展关键词 + 全文词元相关度门控阻止「无共享关键词的同分类高星占榜」，并在精选页改用每次访问生成的 `visitSeed` 抽样轮换货架。
- **单一配色新芽品牌图标（`dbd40c4`，[ADR-0032](../docs/adr/0032-single-scheme-sprout-brand-icon.md)）**：以 `scripts/gen-app-icon.mjs` 生成单一配色的白底绿芽母版并烘焙全平台图标（固定 `48px` 为 ICO 首条目），正式取代 ADR-0005 多模式图标方案。
- **死代码清理与项目更名 YeZi（`2477400`、`b9aa6cf`、`dbd049f`）**：清理退役的 `get_home_feed` 等前后端死代码；将项目由 ZStore 全面更名为 **YeZi**（crate/包名、深链 `yezi://`、清单仓 `yezi-catalog` / `yezi-launchpad`）。
- **Release 资产平台匹配与排序引擎统一（`028cd25`）**：新建 `src-tauri/src/release_assets/`（`vocab.rs`、`single.rs`、`context.rs`、`rank.rs`、`checksum.rs`），统一跨托管源 Release 资产解析、平台/架构匹配与打分排序契约。
- **统一配置分层、趋势下沉与安全收口（`e90b010`、`b3e9d3e`、`7ef5f67`、`6d43083`、`f3b4cde`、`553c381`，[ADR-0034](../docs/adr/0034-unified-config-layering-and-compile-locks.md)）**：将外部源与超参收敛至 `src-tauri/config.toml` 并以 `[compile_locks].locked` 声明编译期锁定路径；将趋势抓源、解析、429 重试与 L2 `trend_board_cache` 整体迁至 Rust 后端 `src-tauri/src/trends/`；移除讨论插图 WebView 远程回退与前端直连更新/外链回退，并收紧 WebView CSP `connect-src`。
- **「我的应用」与设置页收敛及通知原语统一（`a8f6c47`、`c4d7eda`、`c5d82aa`、`6ffdeec`、`02539fa`、`231fff1`）**：精简「我的应用」顶栏与设置页数据/存储分组并同步 ADR-0008 / ADR-0022；修复过期 `app_details` 缓存导致下载旧版本的问题；统一 `Toast` / `InlineNotice` / `StatusBanner` 通知原语与反馈生命周期（`docs/notifications.md`），简化应用详情与待收录/已安装按钮文案并移除冗余的「取消纳管」入口。

---

## 架构演进与取舍清单 (Superseded, Pruned & Trade-offs)

在迭代过程中，部分早期规划、算法或特性做了明确取舍、替换或裁撤，在此集中备注：

### 1. 已被后续架构取代的实现
- **`#01` 品牌图标规范（ADR-0005）→ [ADR-0032](../docs/adr/0032-single-scheme-sprout-brand-icon.md)**：明暗/Tinted 多模式图标体系已退役，统一为单套配色新芽母版与脚本烘焙流程。
- **`#03 feature-app-import` → `#28 local-app-matcher-v2` + `#42 custom-scan-paths-and-node-pm`**：早期粗粒度子串启发式匹配已退役，替换为内存倒排索引、路径/词边界打分、四源扫描与 Node 全局包纳管（[ADR-0028](../docs/adr/0028-inverted-index-and-boundary-safe-local-app-matching.md)、[ADR-0033](../docs/adr/0033-custom-scan-paths-and-node-package-manager-lifecycle.md)）。
- **`#08` / `#25` 前端趋势抓源 → Rust 后端 `src-tauri/src/trends/`**：原前端直连趋势源及客户端重试/解析已迁入 Rust `get_trend_board`，前端仅保留轻量 L1 内存缓存与 `tauriInvoke` 调用。
- **`#09 icon-fix` → `#15` / `#24`**：早期 `{owner}_{repo}.png` 命名与回退逻辑演进为基于 URL 哈希的磁盘缓存、`app_icon_cycles` 与动态系统代理资产收敛（[ADR-0015](../docs/adr/0015-unified-icon-fetch-and-search-alignment.md)、[ADR-0025](../docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md)）。
- **`#20 feature-local-affinity-recommendation` → `#21` + `#23` + ADR-0031**：早期单源推荐与静态榜单被双源融合画像（[ADR-0024](../docs/adr/0024-affinity-scoring-v2-and-shelf-sampling.md)）、可解释精选货架（[ADR-0023](../docs/adr/0023-featured-page-explainable-local-recommendation.md)）与关键词优先相似度/按访问轮换（[ADR-0031](../docs/adr/0031-keyword-first-similarity-and-visit-seed-rotation.md)）取代，并移除前端重复打分器。
- **`#25 richcard-cache-and-pipeline-convergence` → `#26` + `#36` + `#40`**：列表快照与富卡数据从早期复合信封拆分为「瘦 ID 列表索引」+ 独立 `repo_card_cache`（[ADR-0027](../docs/adr/0027-isolated-repo-card-cache-and-slim-id-list-indexes.md)），并收敛至 `CardHydrator` 与 `repoEnrichCache`。
- **`#01` 早期分散式安装器（ADR-0004 部分执行条款）→ `#45 unified-installer-update-engine`（[ADR-0035](../docs/adr/0035-unified-installer-and-inplace-update-engine.md)）**：`commands/installer_*.rs` 与分散的 `executor_*.rs` 收口为 `src-tauri/src/installer/`；修订 Windows `PortableBinary`、Linux `rpm -U` / `AppImage` 托管原位及 macOS `DMG` 降级与 `.app` 原位替换规范。

### 2. 明确裁撤、退役或不做的功能取舍
- **令牌加密存储（`#12` Issue 09 → [ADR-0020](../docs/adr/0020-token-plaintext-risk-acceptance.md)）**：放弃引入 OS 级 DPAPI / Keyring，接受本地 SQLite 明文存储并在导出备份时排除令牌。
- **安装包数字签名校验（`#04` → [ADR-0004](../docs/adr/0004-streaming-installer-and-checksum-verification.md)）**：放弃 Windows WinTrust Authenticode 校验，统一由流式 SHA-256 与官方 `Checksum Manifest` 保证完整性。
- **顶栏速率配额胶囊（`#06` → [`CONTEXT.md`](../CONTEXT.md)）**：顶栏 Rate Limit Pill 已退役，仅保留后台限流头解析广播。
- **待收录「批量 PR 提交」（`#10`）**：已裁撤并删除，保留单应用预填 Issue 提交至 `yezi-catalog`（与 `#29` 开源广场平行共存）。
- **「我的应用」已隐藏筛选签（`#18` 后续精简）**：移除独立「已隐藏」筛选签，隐藏规则统一在规则管理弹窗中管理。
- **精选页顶部画像状态条与未读信号计数（`d137ace`、`a39be74`）**：已从精选页移除，避免干扰货架主体浏览。
- **旧版 `get_home_feed`、前端直连更新回退与 WebView 远程插图回退（`2477400`、`6d43083`、`7ef5f67`、`f3b4cde`）**：已全部移除，严格收口 WebView CSP `connect-src`。
- **整包下载固定总超时截断（`#44`）**：移除 `reqwest` 整包 300s 总超时，仅保留建连超时与分片空闲超时，由协同「取消下载」代替强杀。

### 3. 工程治理与审查归档（非业务特性）
- **`#07 007-code-review-2026-09-20`**、**`#12 012-code-review-2026-10-21`** 与 **`#41 041-code-review-2026-11-25`**：分别记录早期代码审查清单、10-21 安全/工程治理工单与 11-25 全仓 Swarm 审计及六轨并行修复记录。

---

> 协作规则、命令禁忌、UI 数量规范与 IPC 命名约定统一以 [`AGENTS.md`](../AGENTS.md) 为准，此处不再重复抄录。
