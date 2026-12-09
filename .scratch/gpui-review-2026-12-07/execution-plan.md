# GPUI Review Remediation Execution Plan (2026-12-07)

> 上游审查报告：[`code-review-2026-12-07.md`](./code-review-2026-12-07.md)（审查范围：`b9820787` → `gpui` `066d2c7e`，共 20 个提交、1,067 个变更文件）。
> 本目录将报告中的 **39 项 Standards + 85 项 Spec** 发现去重归并，拆分为 **2 个阶段、9 个批次、18 张原子工单**（`issues/01..18-*.md`），严格避免同批文件冲突、跨批顺序倒挂与单票上下文过载。

---

## 1. 阶段与批次总览

### 阶段一：稳定性、规范硬违规与发版安全（Batches 1–6，工单 `01`–`12`）

| Batch | 工单 | 执行方式 | 主题 | 独占/主责路径 | 前置依赖 |
|---|---|---|---|---|---|
| **Batch 1** | `01`, `02` | `01 → 02`（共用 `runtime.rs`） | `yezi-core` 运行时、下载注册表、配置、`z_log` 与图标 I/O | `crates/yezi-core/src/**` | 无 |
| **Batch 2** | `03`, `04` | 可并行 | 打包、NSIS 安装器、`xtask`、CI/CD、配置 Schema 与 `v0.2.4` 夹具 | `xtask/**`, `packaging/**`, `.github/**`, `config.toml`, `crates/yezi-core/src/config/schema.rs`, `crates/yezi-core/tests/**` | 可与 Batch 1 并行（仅 `04` 跑全量 core 测试） |
| **Batch 3** | `05`, `06` | `05 → 06`（共用 `app_store.rs`） | GPUI 底座、壳层、状态机、卡片契约、设计 Token 与 i18n 基础 | `crates/yezi-gpui/src/{main.rs,app_runtime.rs,i18n.rs,assets.rs}`, `shell/**`, `stores/**`, `components/**`, `theme/**`, `locales/**`, `views/view_shell.rs` | 必须先于 Batch 4–6 完成，锁定 `AppStore`、`ViewShell` 与 `components` 契约 |
| **Batch 4** | `07`, `08` | 可并行（`locales/*.json` 若增键仅尾部追加） | Discovery 6 视图（`Featured`, `Search`, `Latest`, `Categories`, `Trends`, `Launchpad`） | `07`: `views/{featured,search,latest,categories}/**`; `08`: `views/{trends,launchpad}/**` | Batch 3 |
| **Batch 5** | `09`, `10` | 可并行（`locales/*.json` 若增键仅尾部追加） | Management 4 视图（`Installed`, `Favorites`, `Pending`, `Settings`） | `09`: `views/{installed,favorites,pending}/**`; `10`: `views/settings/**` | Batch 3 |
| **Batch 6** | `11`, `12` | `11 → 12`（`12` 复用 `11` 弹窗底座与详情切换） | 弹窗体系（`modals/*`）与单实例深链（`single_instance.rs`, `deeplink_router.rs`） | `crates/yezi-gpui/src/modals/**`, `single_instance.rs`, `deeplink_router.rs` | Batch 3（且 `12` 依赖 `07` `SearchResultsView` 深链自动搜索） |

> **并行与串行说明**：
> - **Batch 1 + Batch 2** 可并行推进（Batch 1 内部 `01 → 02` 顺序执行，避免 `runtime.rs` 冲突）。
> - **Batch 3** 内部按 **`05 → 06`** 顺序落地：先由 `05` 接通壳层观察、`TitleBar` 搜索/门面、`ViewShell` 渲染后锚点与 `AppIcon::icon_bg`；再由 `06` 落地 `stores/*`、`app_card.rs`、`theme/scale.rs`、`i18n.rs` 与 `locales/*.json`。
> - **Batch 4、5、6** 在 Batch 3 落地后可按各自目录边界并行（Batch 6 内部建议 `11 → 12`）。

---

### 阶段二：清理、结构重构与最终文档验收收口（Batches 7–9，工单 `13`–`18`）

| Batch | 工单 | 执行方式 | 主题 | 独占/主责路径 | 前置依赖 |
|---|---|---|---|---|---|
| **Batch 7** | `13`, `14` | 可并行 | 死代码/占坑桩/残留清理（`13`）；Core 与打包脚本去重（`14`） | `13`: `.gitignore`, `packaging/icons/{android,ios}/**`, 死代码与 `locales`; `14`: `icons/cache.rs`, `self_update/verify.rs`, `downloader_http.rs`, `utils.nsh`, `bundle.rs` | 阶段一全部完成 |
| **Batch 8** | `15`, `16` | `15 → 16` | GPUI 结构重构拆分：`AppStore`/强类型/JSON 解析/耦合（`15`）→ 千行视图弹窗与前端公共 Helper（`16`） | `15`: `yezi-core/{models.rs,services/icons.rs}`, `stores/**`, `i18n.rs`, `components/app_card.rs` 等; `16`: `views/**`, `modals/**`, `utils/**`, `components/markdown_view.rs` | Batch 7 |
| **Batch 9** | `17`, `18` | 可并行 | 最终文档/注释/测试账本同步（`17`，`ready-for-agent`）；跨平台真机基准与实装演练（`18`，`ready-for-human`） | `17`: `CONTEXT.md`, `README*.md`, `docs/**`, 生产注释与 3 个测试, `parity-ledger.md`; `18`: `map.md` §6, `gpui-06` Issues `01`/`02` | Batch 8 |

---

## 2. 全量去重映射表（零遗漏核对）

> 下表确保 [`code-review-2026-12-07.md`](./code-review-2026-12-07.md) 中的每一项发现均落入唯一主责工单。编号规则：`S-01..S-27` = Standards (a) Hard Violations 1..27；`S-28..S-32` = Standards (b) 运行时/打包隐患 1..5；`S-33..S-39` = Standards (b) Fowler 异味 1..7；`G<n>-a/b/c<k>` = Spec Group `<n>` 对应小节第 `<k>` 条。

| 工单 | 状态标签 | 覆盖 Standards 项 | 覆盖 Spec 项 | 核心内容摘要 |
|---|---|---|---|---|
| **01** | `ready-for-agent` | S-02, S-05, S-32 (部分) | G1-a2, G1-c1, G1-c2, G1-c3, G1-c6, G1-c7, G1-c8 (部分) | `CoreRuntime` Arc 环、`DownloadRegistry` 终态、`state.scope`、`config` 通道参数、`self_update` 池化/回退/正向验签 |
| **02** | `ready-for-agent` | S-24 (`z_log.rs`), S-25, S-32 (部分) | G1-a3 (`get_confirmed_icons_batch`), G1-c4, G1-c5, G1-c8 (部分) | `z_log` prune/轮转/`stdout`/`.bak`/`README.txt`/tag 映射、`icons/service.rs` 阻塞落盘、路径与 URL 混返 |
| **03** | `ready-for-agent` | S-01, S-03, S-30, S-31, S-32 (`poll_ci`) | G6-a5, G6-c2, G6-c3, G6-c5, G6-c6, G6-c7 | Preview NSIS 误删 `com.yezi.app`、`MANUFACTURER` (`yezi`)、NSIS `SemverCompare`/`/P`/`taskkill`、`xtask` SSOT、Linux `.deb`/`hicolor`、`poll_ci_completion` |
| **04** | `ready-for-agent` | S-28, S-29 | G6-a3, G6-c1, G6-c4, G6-c8 | Preview 自更新 404、`release-gpui.yml` `v*` 与通道守卫、`tauri_v0_2_4_sanitized` `v9` 修复与 `v9→v10` / `stable` 测试 |
| **05** | `ready-for-agent` | S-06, S-22 (`TitleBar`), S-23, S-24 (`main.rs`) | G2-a2 (`app_icon`), G2-a3 (`Locale` 闪帧), G2-c1, G2-c2, G2-c3, G2-c5, G2-c6, G2-c7, G2-c10, G2-c11, G3-c12 | `ToastStore`/`IconStore`/`AssetImageCache` 观察、macOS/Linux 拖拽与关窗保存、`TitleBar` 监听/门面/搜索锁死、`ViewShell` 滚轮与锚点契约、`AppIcon`、`eprintln!` |
| **06** | `ready-for-agent` | S-04, S-07, S-10 (通用 i18n/术语), S-17, S-24 (`i18n.rs`) | G2-a1, G2-a2 (`app_card`), G2-a3 (其余), G2-c4, G2-c8, G2-c9, G3-c5 (`AppStore`), G3-c10 (`AppStore`) | `DownloadStore` 卡死与取消、`InstallActionButton` 启动模式、`AppCard` `icon_bg`、`ui_prefs` 键名、已装平台回退、CJK 字体、Emoji/术语/裸数字、`RecentStrip`/回填支撑 |
| **07** | `ready-for-agent` | S-14 (`search`), S-18, S-21 (`featured`/`latest`/`categories`), S-39 (`feedback_menu`) | G3-a4, G3-a5 (`Categories`/`recent_views_mask`), G3-c1, G3-c10 (`Featured`), G3-c11, G3-c12 (验证), G3-c13 | 在线搜索重入 Panic、L2/SWR/翻页/错误通知、Search `CountBadge`/`FilterEmptyState`/深链自动搜索、`RecentStrip`、Categories 布局、手搓错误横幅 |
| **08** | `ready-for-agent` | S-09 (`trends`/`launchpad`), S-12 (`trends`/`launchpad`), S-14 (`launchpad`) | G3-a1, G3-a2, G3-a3, G3-a5 (`Launchpad` 网格), G3-a6, G3-c2..G3-c9, G3-c14 | Trends/Launchpad 图标门控漂移、`FilterEmptyState` 参数错位、回填消费、离页清理、Launchpad 卡片详情/图标/本地标/滚动/刷新、Trends 裸行与富化 |
| **09** | `ready-for-agent` | S-08, S-10 (`draft_form`), S-11, S-12 (`favorites`/`installed`/`pending`), S-13, S-20 (`pending/*`) | G4-a1..a4, G4-b1, G4-c1..c7, G4-c10 (部分), G4-c11 (部分) | Favorites 角标/0-6 空白/刷新锁死/L2/`on_move_in`、Installed 隐藏签与 `Downloads`、Pending 自动补全/竞态/非 GitHub/平台计数/表单缺项/`FeedbackState` |
| **10** | `ready-for-agent` | S-15 (`affinity_privacy`), S-20 (`settings/*`), S-22 (`settings/*`) | G4-a5, G4-c8, G4-c9, G4-c10 (OAuth/Settings), G4-c11 (Settings) | Settings 深链锚点滚动、客户端更新 `0%`/`exit(0)`/取消、OAuth 退避/事件/多托管源、隐私 7 字段与 `StatusTag`、`FeedbackState` 4 处收口、静音吞错 |
| **11** | `ready-for-agent` | S-10 (detail/discussion/submit 文案), S-15 (`header`), S-16, S-19, S-21 (`readme`), S-22 (`discussion`), S-39 (`launchpad_submit`) | G5-a1, G5-a6 (`cycle_icon`/评论测试), G5-c1, G5-c3, G5-c4, G5-c5, G5-c7, G5-c10 (部分) | `LaunchpadDiscussion`/`Submit` Tokio Panic、`forge_host="main"`、`ModalShell` 静态 ID & Footer、`ModalHost` 滚轮/Tab、`AppDetailModal` 原地切换与计数/文案 |
| **12** | `ready-for-agent` | S-09 (`share_badge`), S-10 (`MAX_CUSTOM_SCAN_DIRS`, `profile`), S-14 (`collection_preview`), S-24 (`single_instance`) | G5-a2..a5, G5-a6 (pipe/comments), G5-c2, G5-c6, G5-c8, G5-c9, G5-c10 (其余) | `yezi://search` 深链、`CollectionPreview`/`Share`、`AppImport` 20 上限与跳转、`DeveloperProfile` 过滤与防叠窗、`RulesManager`、`ShareBadge`、`single_instance` 超时与日志标签 |
| **13** | `ready-for-agent` | S-35 | G1-a3 (`Platform`/`NotFound`), G1-a4 (`EventRecorder` feature), G1-b1, G2-b1 (`current_search_id`), G3-b1, G6-b1 | 死代码/占坑桩/死字段/未使用 i18n 键清理、`Option<bool>` IPC 遗留、`.gitignore` Node 残留、未用移动端图标 |
| **14** | `ready-for-agent` | S-33 (Core/Packaging/Xtask) | — | Core 手写 base64 替换、`TempFileGuard` 去重、NSIS `CheckIfAppIsRunningFn` 去重、`xtask` hicolor 表去重 |
| **15** | `ready-for-agent` | S-33 (`app_store`/JSON 解析), S-34 (`app_store`), S-36 (组件/Store 侧), S-37, S-39 (`String` 状态) | — | 拆分 `app_store.rs`（2,917 行）、替换 3 套手写 JSON 解析、强类型下载状态枚举、收口 `AppCard`/`HeroBanner`/`ShelfCard` 耦合与 Middle Man |
| **16** | `ready-for-agent` | S-33 (前端 Helper/内边距), S-34 (千行视图弹窗/`draft_form`), S-36 (`trends`/`profile`), S-38, S-39 (`char`/`for_test`) | — | 拆分 6 个千行 View/Modal 与 17 字段表单、提取前端公共 Helper 与消除双重内边距、消除 9 处 `too_many_arguments`、枚举替换 `char`、重命名 `set_search_query_for_test` |
| **17** | `ready-for-agent` | S-26, S-27 | G1-a1, G1-a4 (其余), G2-a3 (`36px` 文档), G2-b1 (`ADR-0035`), G6-a4, G6-c9 | 文档去 Web/CSS 术语、生产代码变更史/Group 注释统一清理、`map.md`/`parity-ledger.md` 基准与 3 个缺失测试、`gpui-baseline` 标签与构建说明对齐 |
| **18** | `ready-for-human` | — | G6-a1, G6-a2 | 跨平台真机安装卸载实测、同机 `v0.2.4` 对比与 400 行帧率压测、RSS 分析、覆盖矩阵冒烟签收、`actionlint` / `workflow_dispatch` 演练 |

---

## 3. 每批通用执行与验收门禁

1. **工单状态流转**：开工将工单 `Status:` 改为 `claimed`；完成后勾选 Acceptance Criteria、在 `## Comments` 记录实际改动和验证命令输出，再将 `Status:` 置为 `resolved`。
2. **验证门禁**：
   - 涉及 `yezi-core` / `xtask` 的批次：`cargo test -p yezi-core`（或 `cargo test --workspace`）与 `cargo clippy --all-targets -- -D warnings` 全部通过。
   - 涉及 `yezi-gpui` 的批次：`cargo test -p yezi-gpui`、`cargo check --workspace` 与 `cargo clippy --all-targets -- -D warnings` 全部通过（并在涉及视图/弹窗的工单补齐 headless `VisualTestContext` 或单元回归测试）。
   - 涉及 `packaging/windows/*.nsi` 或 `.github/workflows/` 的批次：如本机装有 `makensis` / `actionlint` 则执行校验；未安装时在 `## Comments` 明确标注环境限制。
3. **只读范围约束**：本修复计划面向 `gpui` 分支（`Z:/rust_workplace/yezi-gpui`），**不要修改 `main` 分支任何内容**。
