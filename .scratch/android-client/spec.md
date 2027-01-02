# Android 客户端 · 总规格

**01–12（含 09A）已实施 · 22 个主步骤 + 09A · 77 张工单**　[功能对照表](coverage.md) · [规格索引](../README.md) · [领域契约](../../CONTEXT.md)

Android 使用 Tauri 2、React 和内置 Kotlin 桥接。目标是覆盖两个桌面端用户能使用的全部非插件、非桌面专属功能。相同输入沿用共享核心的业务结果。界面按手机交互设计，受系统限制的动作保留用户目标、确认步骤和失败反馈。桌面稳定版 Tauri 和预览版 GPUI 保持各自的启动、安装、插件和发布行为。

01–08 打通搜索、下载、安装和升级，交付首版候选。09–21 完成其余桌面功能。22 对照两个桌面端逐项验收。08 和 22 都不执行公开发布，正式渠道或签名未确定时可用隔离测试包继续后续开发，发布结论保持受阻。

## 当前进度

[09 已完成两轮隔离复验](../android-09-settings/evidence/review/README.md)。[08 正式发布仍受阻](../android-08-release/evidence/decision.md)。工单的 Status 表示分诊，实施与验收结论见各工单 Comments 和证据。

[09A 移动平台边界](../android-09a-platform/evidence/review/README.md)和 [10 账号与会话](../android-10-account/evidence/review/README.md) 已完成各自两轮复验。09A 与 10 的集成结果见[原样包与回放区别](../android-10-account/evidence/review/apk.md)、[设备记录](../android-10-account/evidence/review/device.md)和[移动视觉证据](../android-10-account/evidence/review/visual.md)。账号使用模拟身份，后续消费者仍须接入并复验。ARM64 真机和正式发布条件仍未通过验收。

[11 全平台发现、在线搜索与趋势](../android-11-discovery/evidence/review/README.md) 已完成两轮评审和复验，最终产品 `a9b7d5af`。整榜限流由固定响应验证，真实账号登录未执行。未收录项目的「移入收录」由 15 接入，分享由 19 接入。

[12 完整详情、README 与构建资产](../android-12-detail/evidence/README.md) 已完成开发、两轮评审和最终复验，产品 `f471c2a7`。三张工单的验收均通过，iOS 为宿主模拟。[评审记录](../android-12-detail/evidence/review/README.md)列出处理结果和安装包摘要。发布仓已转移的项目只能在发布页下载。作者页由 13 接入，后台队列由 18 接入，分享由 19 接入。

下一步是 [13 收藏、关注、Star 与作者](../android-13-library/spec.md)。按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，11–22 沿用 [09A 能力矩阵](../android-09a-platform/spec.md#能力矩阵)的三组场景，按动作验证可用和不可用路径。模拟场景仅验证契约。iOS 实机交付单独规划。

## 从哪里开始

按表中顺序推进。涉及后续页面的入口先用固定响应验证行为，待对应步骤接入后再做端到端验收。交叉编译、设备运行、安装成功和可分发分别记录。

| 步骤 | 可演示的结果 | 该步结束时仍不可做 |
| --- | --- | --- |
| [01 · 共享核心解耦](../android-01-core/spec.md) | Android ARM64 编译并链接核心，两个桌面壳通过回归 | 启动手机应用 |
| [02 · 移动壳与设备启动](../android-02-shell/spec.md) | 手机冷启动、离线读种子、退后台再回来 | 浏览完整目录 |
| [03 · 浏览、详情与收藏](../android-03-catalog/spec.md) | 搜索 LocalSend，查看发布来源，断网重启仍能找到收藏 | 推荐或下载 APK |
| [04 · APK 选择](../android-04-assets/spec.md) | 按设备能力列出单 APK 候选及不适配原因 | 用文件名断言包内容 |
| [05 · 下载与核验](../android-05-download/spec.md) | 下载到私有目录，核对来源、文件和包身份，取消或重试 | 调起安装器 |
| [06 · 系统安装](../android-06-install/spec.md) | 用户确认安装，叶子根据系统结果更新状态 | 自动安装或批量更新 |
| [07 · 我的应用与更新](../android-07-updates/spec.md) | 用户检查更新，核对目标后覆盖安装，按需打开或卸载 | 管理手机上全部应用 |
| [08 · 首版候选验收](../android-08-release/spec.md) | 在真机验证安装、升级和恢复，产出可复验的候选包 | 自动对外发布 |

第一轮评审节点是 **03 可浏览版**、**06 可安装版**、**08 首版候选**。若 04–06 未通过，可继续验收浏览版，隐藏未就绪动作。没有安装和更新证据时不标记为完整首版。

## 09–22 · 桌面功能对齐与完整候选

09A 沿用首页、发现、我的，16 接入广场后形成首页、发现、广场、我的四个入口。发现包含分类、最新、趋势及全局搜索。我的包含账号、收藏与关注、我的应用、收录、下载管理及设置。详情、作者、合集与讨论可以从多个入口打开，返回恢复到发起页面。分享、收藏等入口随对应工单接入。

| 步骤与规格 | 可验收结果 | 独立工单 |
| --- | --- | --- |
| [09 · 设置中心、网络与清单](../android-09-settings/spec.md) | 用户能切换外观和语言、调整网络并管理额外收录源。 | [01](../android-09-settings/issues/01-appearance.md) · [02](../android-09-settings/issues/02-network.md) · [03](../android-09-settings/issues/03-sources.md) |
| [09A · 移动平台边界与界面回归](../android-09a-platform/spec.md) | 复核已有页面，无 Android 桥也能验证浏览和设置，Android 安装链路保持可用。 | [01 · 能力快照](../android-09a-platform/issues/01-capabilities.md) · [02 · 浏览隔离](../android-09a-platform/issues/02-browse.md) · [03 · 设置回归](../android-09a-platform/issues/03-regression.md) |
| [10 · GitHub 登录、账号与会话](../android-10-account/spec.md) | 用户能通过设备码登录、查看账号与授权状态、退出账号和重新授权。 | [01](../android-10-account/issues/01-device.md) · [02](../android-10-account/issues/02-session.md) · [03](../android-10-account/issues/03-actions.md) |
| [11 · 全平台发现、在线搜索与趋势](../android-11-discovery/spec.md) | 手机默认展示 Android，也能浏览其他平台、查找开源平替和未收录仓库，查看最新与趋势。 | [01](../android-11-discovery/issues/01-platform.md) · [02](../android-11-discovery/issues/02-search.md) · [03](../android-11-discovery/issues/03-trends.md) |
| [12 · 完整详情、README 与构建资产](../android-12-detail/spec.md) | 用户能阅读项目文档、切换同版构建资产、对比相似项目，并区分可安装和仅下载的文件。 | [01](../android-12-detail/issues/01-metadata.md) · [02](../android-12-detail/issues/02-readme.md) · [03](../android-12-detail/issues/03-files.md) |
| [13 · 收藏、关注、GitHub Star 与开发者](../android-13-library/spec.md) | 用户能分别管理本地收藏、发版关注和 GitHub Star，查看开发者并关注作者。 | [01](../android-13-library/issues/01-tabs.md) · [02](../android-13-library/issues/02-watch.md) · [03](../android-13-library/issues/03-star.md) · [04](../android-13-library/issues/04-profile.md) |
| [14 · 个性化精选与隐私控制](../android-14-recommend/spec.md) | 用户能选择兴趣、了解推荐理由、调整偏好和关闭推荐信号。 | [01](../android-14-recommend/issues/01-shelves.md) · [02](../android-14-recommend/issues/02-privacy.md) · [03](../android-14-recommend/issues/03-feedback.md) |
| [15 · 收录草稿、本地库与官方申请](../android-15-catalog-editor/spec.md) | 用户可从仓库创建草稿，收录到本地，再提交官方目录申请并跟踪状态。 | [01](../android-15-catalog-editor/issues/01-draft.md) · [02](../android-15-catalog-editor/issues/02-validation.md) · [03](../android-15-catalog-editor/issues/03-overlay.md) · [04](../android-15-catalog-editor/issues/04-issue.md) |
| [16 · 开源广场、讨论与作品投稿](../android-16-launchpad/spec.md) | 用户能发现新作品，阅读讨论、回复和表达反馈，作者能预检并提交作品。 | [01](../android-16-launchpad/issues/01-feed.md) · [02](../android-16-launchpad/issues/02-read.md) · [03](../android-16-launchpad/issues/03-write.md) · [04](../android-16-launchpad/issues/04-submit.md) |
| [17 · 我的应用、更新规则与批量操作](../android-17-management/spec.md) | 用户能纳管可见应用，按规则检查更新，查看变更并逐项确认批量升级。 | [01](../android-17-management/issues/01-inventory.md) · [02](../android-17-management/issues/02-rules.md) · [03](../android-17-management/issues/03-batch.md) · [04](../android-17-management/issues/04-history.md) |
| [18 · 下载管理、后台任务与通知](../android-18-background/spec.md) | 用户能离开页面继续下载，管理任务和通知，并在回到应用后恢复准确状态。 | [01](../android-18-background/issues/01-storage.md) · [02](../android-18-background/issues/02-transfer.md) · [03](../android-18-background/issues/03-schedule.md) |
| [19 · 协议深链、合集与分享徽章](../android-19-share/spec.md) | 用户能从外部链接进入指定内容，分享项目和合集，预览后选择要安装的应用。 | [01](../android-19-share/issues/01-routes.md) · [02](../android-19-share/issues/02-collection.md) · [03](../android-19-share/issues/03-badge.md) |
| [20 · 用户数据备份、恢复与诊断](../android-20-data/spec.md) | 用户可在手机和桌面之间迁移允许共享的数据，导出脱敏日志排查问题。 | [01](../android-20-data/issues/01-export.md) · [02](../android-20-data/issues/02-import.md) · [03](../android-20-data/issues/03-diagnostics.md) |
| [21 · 叶子自身更新与渠道隔离](../android-21-client-update/spec.md) | 用户可以检查叶子自身版本、查看说明、取消或重试更新，并在重开后确认升级结果。 | [01](../android-21-client-update/issues/01-offer.md) · [02](../android-21-client-update/issues/02-install.md) · [03](../android-21-client-update/issues/03-recover.md) |
| [22 · 全功能对照与发布验收](../android-22-parity/spec.md) | 逐项证明 Android 与桌面共享行为一致，记录平台差异和未通过项。 | [01](../android-22-parity/issues/01-audit.md) · [02](../android-22-parity/issues/02-journeys.md) · [03](../android-22-parity/issues/03-candidate.md) |

09–22 的工单引用桌面命令便于追溯。只有在移动端需要该能力时才通过共享门面提供受限接口。跨步骤入口由后一步负责接通，并复测前一步的入口和返回路径。为便于独立验收，测试使用固定响应和受控账号，不能对真实项目自动提交 Issue、点赞、发言或发布版本。

## 01–08 · 首版工单

01–08 共 28 张，09 与 09A 各 3 张，10–22 共 43 张。各步独立编号，跨步引用用「步骤号-工单号」。每张工单列出直接前置，完成时在工单的 Comments 下附验收证据。前置对应功能和测试依赖，未通过的发布条件持续记录到 22。

| 步骤 | 工单 |
| --- | --- |
| [01 · 共享核心解耦](../android-01-core/spec.md) | [01 记录桌面基线与 Android 工具链](../android-01-core/issues/01-baseline.md) · [02 隔离目标依赖与宿主识别](../android-01-core/issues/02-targets.md) · [03 拆分启动、事件恢复与关闭](../android-01-core/issues/03-runtime.md) · [04 验证 NDK 编译与最终链接](../android-01-core/issues/04-link.md) · [05 固化架构检查与双桌面回归](../android-01-core/issues/05-regression.md) |
| [02 · 移动壳与设备启动](../android-02-shell/spec.md) | [01 建立独立移动工程](../android-02-shell/issues/01-workspace.md) · [02 接入沙盒、启动快照和事件](../android-02-shell/issues/02-bootstrap.md) · [03 验证内置 Kotlin 调用和命令权限](../android-02-shell/issues/03-native.md) · [04 在设备验收启动与返回](../android-02-shell/issues/04-device.md) |
| [03 · 浏览、详情与收藏](../android-03-catalog/spec.md) | [01 复用目录查询和缓存](../android-03-catalog/issues/01-queries.md) · [02 实现移动导航与发现页](../android-03-catalog/issues/02-navigation.md) · [03 打通详情和离线收藏](../android-03-catalog/issues/03-favorites.md) |
| [04 · APK 选择](../android-04-assets/spec.md) | [01 保留 ABI 和构建资产证据](../android-04-assets/issues/01-evidence.md) · [02 实现 Android 候选选择](../android-04-assets/issues/02-ranking.md) · [03 展示适配依据并确认选择](../android-04-assets/issues/03-selection.md) |
| [05 · 前台下载与核验](../android-05-download/spec.md) | [01 提取共享传输与摘要校验](../android-05-download/issues/01-transfer.md) · [02 管理私有文件与下载尝试](../android-05-download/issues/02-tasks.md) · [03 核对实际包信息](../android-05-download/issues/03-inspect.md) · [04 呈现进度和核验结论](../android-05-download/issues/04-progress.md) |
| [06 · 用户确认与系统安装](../android-06-install/spec.md) | [01 确认安装目标和来源授权](../android-06-install/issues/01-consent.md) · [02 提交受控系统安装会话](../android-06-install/issues/02-session.md) · [03 恢复安装结果并验收真机](../android-06-install/issues/03-reconcile.md) |
| [07 · 我的应用与手动更新](../android-07-updates/spec.md) | [01 建立我的应用与有限查询](../android-07-updates/issues/01-inventory.md) · [02 手动检查发布版本](../android-07-updates/issues/02-check.md) · [03 验证覆盖升级、打开和卸载](../android-07-updates/issues/03-upgrade.md) |
| [08 · 首版候选验收](../android-08-release/spec.md) | [01 生成可复验候选包](../android-08-release/issues/01-candidate.md) · [02 完成设备、隐私与桌面矩阵](../android-08-release/issues/02-matrix.md) · [03 形成发布候选验收结论](../android-08-release/issues/03-decision.md) |

## 谁做决定

| 位置 | 职责 | 约束 |
| --- | --- | --- |
| React 移动界面 | 导航、触摸、渲染、明确的用户选择 | 不自行解析版本、拼下载地址或推断安装结果 |
| Tauri 2 移动壳 | 注入沙盒路径，转发命令、事件及系统回调 | 业务只经 `yezi-core` 门面，不直接访问数据库、网络或内部 crate |
| Rust 共享核心 | 目录、缓存、推荐、发布仓、选包、下载、状态变更与恢复 | 在现有分层内实现一次，按目标系统装配，不按 Tauri / GPUI 分叉 |
| 随 APK 编译的 Kotlin 代码 | 读取系统事实，检查包信息，发起系统交互并回报结果 | 只接受本应用的受限请求，不提供加载外部代码的接口 |

**Android 不提供叶子插件系统。** 不依赖 `yezi-plugins`，不随包携带 Bun、插件目录、SDK 或市场，不启动插件宿主，不申请插件授权，不显示插件页、设置或 README 插件操作。Kotlin 与 Rust 的连接方式属于壳内实现。即使内部使用 Tauri 官方移动桥接机制，也不向用户暴露可安装的扩展。桌面插件仍按 [ADR-0042](../../docs/adr/0042-plugin-trust.md) 运行。

## 贯穿各步的约束

- 移动界面遵循 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)。按[移动界面证据](coverage.md#移动界面证据)记录。09A 复核已有页面，10–21 新增页面随工单验证浅色、深色及窄屏大字号，22 汇总截图。按交付进度显示入口，保留所有确认、失败及恢复路径。
- 共享配置、目录种子、品牌源分别取自 `config/yezi.toml`、`assets/data/catalog.json`、`assets/brand/`。不复制手机专版目录，不把广场数据写入目录表。
- 同一个 `app_id` 指向源码项目。有效发布仓、Release、构建资产、Android 包名和设备上的安装记录要分别校验。平台标记只说明项目声明支持 Android。
- 能力不可用、查询失败、确认为空分开表达。迟到的搜索、下载、安装和检查结果不能覆盖新一次操作。界面恢复按 [ADR-0041](../../docs/adr/0041-core-event-ownership.md) 先读快照再对齐增量。
- 沿用 [ADR-0037](../../docs/adr/0037-unified-core-workspace-and-layered-crates.md)。修改共享行为时先验证核心，再分别验证两个桌面壳和移动壳的调用、失败、延迟及恢复路径。禁止为通过 Android 编译关闭桌面测试或降低默认功能。
- 每步验收记录提交号、工具链、命令、目标或设备、结果及未跑项。分别标记通过、失败、受阻、未执行。依赖树检查不能代替编译，模拟器不能代替真机，生成安装包不能代替安装验证。

## 范围与平台差异

移动端项目独立放在 `apps/mobile`，主线使用 ARM64 真机，x86_64 模拟器辅助。01–08 聚焦单 APK、前台下载和手动更新检查。首个候选包面向直接分发。最低系统版本、正式包名和签名归属在 02 和 08 分别确定。正式发布渠道单独决定。

账号与 GitHub 数据同步见 10、13、14，广场互动和投稿见 16，后台传输与提醒见 18，叶子自身更新见 21。桌面没有的跨设备云同步、独立实时聊天服务、iOS 客户端交付、静默安装及商店实际上架不在范围。分包和 AAB 可按下载策略查看和导出，本规格不承诺在手机上直接安装这些格式。平台限制、排除理由与逐项验收见[功能对照表](coverage.md)。
