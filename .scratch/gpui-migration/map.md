# YeZi 桌面端迁移至纯 GPUI 总路线图（GPUI Migration Master Map）

> 状态：Implemented — 6 组 Spec、30 个 Issue 已全部落地，`gpui-review-2026-12-07` 复审工单 01–17 已收口；§6 真机实测基准待人工工单 18 补录。
> 关联契约：`CONTEXT.md`（D1–D10 架构原则与领域词汇表）、`docs/count-display.md`、`docs/notifications.md`、`docs/logging.md`、`docs/adr/0001`–`0036`。
> **ADR 冲突声明**：_Contradicts ADR-0001 (Tauri 2 + React 19 desktop frontend architecture), worth reopening because native Rust + GPUI removes WebView/JSON-IPC/base64-icon overhead and unifies domain types in one Cargo workspace; superseded on the `gpui` branch by `ADR-0036`._

---

## 1. 已确认的核心决策

1. **UI 框架**：`gpui` + `gpui-component`（输入框含 IME、浮层、虚拟列表、Markdown），主题层完整覆写为 YeZi **Linear 去彩单色（D4）** Token。
2. **完全 GPUI，零 Web 前端**：`gpui` 分支自 Group 1 起删除 `src-tauri/` 桌面壳、`src/` React 前端、Live Demo（`vite.demo.config.ts`、`src/demo/`、`deploy-demo.yml`）与全部 Node 工具链（`package.json`、`pnpm-*`、`node_modules`、`vite*`、`tsconfig.json`、`vitest.config.ts`、`index.html`）。不设过渡期 Tauri 薄壳，不保留任何 Live Demo。
3. **双版本并行开发**：`main` 分支继续开发并发布 Tauri + React 版（含 Live Demo 与 `yezi-webx` 集成，本路线图不触碰）；`gpui` 分支独立推进，二者长期共存（见 §3）。
4. **发版工具链纯 Rust**：`scripts/*.mjs`（`build-latest-json` / `bump-version` / `release` / `gen-app-icon`）移植为 `xtask` crate（`cargo xtask <cmd>`），签名与图标烘焙不再依赖 `tauri signer` / `tauri icon`。
5. **客户端自更新**：`yezi-core` 纯 Rust 自更新，兼容既有 `latest.json` / `latest-cn.json` 双清单 Schema 与 minisign 公钥（Tauri 签名密钥原样复用）。
6. **领域与规范零妥协**：完整保留 D1–D10、双维目录筛选、`docs/count-display.md`、`docs/notifications.md` 五态通知、双语单一真源与 `config.toml` `[compile_locks]`（ADR-0034）。

---

## 2. 目标仓库拓扑（`gpui` 分支）

```text
yezi/
├── Cargo.toml              # Workspace：crates/yezi-core、crates/yezi-gpui、xtask；default-members = ["crates/yezi-gpui"]
├── config.toml             # 统一配置中枢 SSOT（ADR-0034，自 src-tauri/config.toml 迁入）
├── catalog.json            # 种子清单兜底（ADR-0009）
├── crates/
│   ├── yezi-core/          # 零 UI 依赖：DB/Forge/Catalog/Installer/Scanner/Trends/Launchpad/Icons/OAuth/Services/Events/Runtime/SelfUpdate/Log
│   └── yezi-gpui/          # 二进制名 `yezi`：Theme/I18n(locales/)/Assets/Stores/Primitives/9 Views/9 Modals/DeepLink/SingleInstance
├── xtask/                  # bundle / sign / latest-json / bump / release / icons
└── packaging/              # icons/（含源 SVG）、windows/（NSIS）、macos/、linux/
```

---

## 3. 双版本共存规则（贯穿全部 Group）

### 3.1 基线与对照源

- 基线为分叉点提交 **`3ce119d`**（仓库未打 `gpui-baseline` 标签；旧 Issue 中的 `gpui-baseline:` 一律读作 `3ce119d:`）。所有「对标 `src/...`」均指 `git show 3ce119d:src/...`（React 源码在 `gpui` 分支已删除，只读参考）。`main` 纯文档提交 `b982078` 后续合入 `gpui`，故 `git merge-base main gpui` 显示为 `b982078`。
- **对照账本** `.scratch/gpui-migration/parity-ledger.md`（Group 1 Issue 01 生成）：
  - **视图/组件账本**：每个 React 视图、组件、hook、服务 → 目标 GPUI Issue 与 Rust 模块，移植完成时记录所对标的 `main` 提交 SHA；
  - **测试账本**：`3ce119d` 上全部 `src/**/*.test.ts(x)`（158 个）逐一标注「移植到 `<Issue>` 的 Rust 测试」或「随 WebView/JSON-IPC 失效（写明原因）」。Group 6 Issue 04 要求账本零「未处理」行。

### 3.2 主干同步

- **后端**：Group 1 Issue 01 以「纯重命名提交」完成 `src-tauri/src/** → crates/yezi-core/src/**`（`commands/` → `services/`），内容修改放在后续提交，保证 `git merge main` 能经重命名检测把 `main` 的后端修改落到新路径；重命名映射表写入 `parity-ledger.md`。
- **前端**：`main` 上 `src/` 的后续修改无法合并，按账本 `git log <已对标 SHA>..main -- <React 路径>` 列出差异后手工移植到对应 GPUI 模块，并刷新 SHA。

### 3.3 运行期隔离（`[app].channel`，纳入 `[compile_locks]`）

| 项 | `preview`（`gpui` 分支默认） | `stable`（Group 6 Issue 03 显式切换后） |
|---|---|---|
| 数据目录标识 | `com.yezi.app.preview` | `com.yezi.app`（与 Tauri 版同一 `yezi.db`） |
| `yezi://` 协议注册 | 不注册（避免抢占 Tauri 版） | 注册 |
| 单实例端点 | `…preview` 后缀 | 正式名 |
| 更新清单 | `latest-preview.json` / `latest-preview-cn.json` | `latest.json` / `latest-cn.json` |

另支持 `YEZI_DATA_DIR` 环境变量覆盖数据目录（开发与测试隔离）。`stable` 切换是否发生、何时发生由维护者决定，不在默认交付范围内（见 Group 6 Issue 03）。

---

## 4. 六大 Spec-Issues 组与全局依赖拓扑

```text
[Group 1: gpui-01-core-decoupling]          (5: 基线+仓库瘦身+机械迁移、CoreRuntime 与事件总线、服务门面收敛、独立日志与窗口几何、纯 Rust 自更新)
                │
                ▼
[Group 2: gpui-02-design-system-and-shell]  (6: 能力 Spike+启动桥、D4 主题、i18n/SVG、共享原语/图标管线、全局 Store、壳层/列表)
                │
       ┌────────┴────────┬──────────────────────┐
       ▼                 ▼                      ▼
[Group 3: discovery]  [Group 4: management]  [Group 5: modals-and-rich-flows]
 (5 issues)            (4 issues)             (6 issues)
       └────────┬────────┴──────────────────────┘
                ▼
[Group 6: gpui-06-packaging-and-release]    (4: xtask 打包签名、CI/发版流水线、通道切换与 Tauri→GPUI 升级桥、ADR-0036 与回归门禁)
```

| 组 | 目录 | 核心主题 | Issue | 前置 |
|---|---|---|---|---|
| 1 | [`gpui-01-core-decoupling`](../gpui-01-core-decoupling/spec.md) | 基线标签、删除 Web/Tauri、`yezi-core` 提取、事件总线、服务门面、日志、自更新 | 5 | 无 |
| 2 | [`gpui-02-design-system-and-shell`](../gpui-02-design-system-and-shell/spec.md) | GPUI 能力验证与启动、D4 主题、i18n/图标、共享原语、全局 Store、壳层 | 6 | Group 1 |
| 3 | [`gpui-03-discovery-views`](../gpui-03-discovery-views/spec.md) | 精选 / 搜索 / 最新 / 分类 / 趋势 / 广场 | 5 | Group 2 |
| 4 | [`gpui-04-management-and-settings`](../gpui-04-management-and-settings/spec.md) | 我的应用 / 收藏关注 Star / 收录页 / 设置 6 分组 | 4 | Group 2 |
| 5 | [`gpui-05-modals-and-rich-flows`](../gpui-05-modals-and-rich-flows/spec.md) | 9 弹窗 + 安装门禁、Markdown、深链与单实例 | 6 | Group 2（深链联动 3/4） |
| 6 | [`gpui-06-packaging-cutover-and-verification`](../gpui-06-packaging-cutover-and-verification/spec.md) | xtask 三平台打包签名、CI/CD、通道切换、ADR-0036 与回归 | 4 | Group 3、4、5 |

---

## 5. 全功能迁移覆盖矩阵

- **视图（9）**：`home`（精选 + 搜索结果态）、`latest`、`categories`、`trends`、`launchpad`、`pending`、`installed`、`favorites`、`settings`。
- **弹窗（9 + 1）**：`AppDetailModal`、`DeveloperProfileModal`、`AppImportModal`、`RulesManagerModal`、`LaunchpadDiscussionModal`、`LaunchpadSubmitModal`、`ShareBadgeModal`、`CollectionPreviewModal`、`CollectionShareModal` + 安全门禁 `InstallConfirmDialog`。
- **后端事件（10）**：`quota-updated`、`watch-updated`、`oauth-expired`、`affinity-updated`、`catalog-synced`、`icon-ready`、`download-progress`、`update-check-progress`、`update-item-found`、`update-check-finished` → `CoreEvent` 10 个变体。
- **前端进程内事件（8，原 `window` CustomEvent）**：`yezi:custom-apps-changed`、`yezi:data-imported`、`yezi:oauth-changed`、`yezi:detail-cache-invalidate`、`yezi:toast`、`yezi:reset-platform-filter`、`yezi:catalog-synced`、`yezi:affinity-updated` → GPUI 强类型 `AppEvent`（Group 2 Issue 05），另新增驱动列表自动分页的 `ViewNearBottom`，共 9 个变体。
- **WebView 本地存储（不迁移，首启回落默认值）**：`yezi:platform-filter:v2`、`yezi.trends.opts`、`yezi.starred.opts`、`yezi_recent_views_mask`、`yezi:pending.sectionPrefs` → 改存 SQLite `ui_prefs`（Group 1 Issue 03 提供 API）。
- **系统能力**：无边框自定义标题栏与窗口尺寸记忆、`yezi://` 7 路由深链（冷启动 CLI 参数 + Windows 运行期协议注册）、系统代理实时感知与多池隔离、原生文件/目录选择（GPUI `prompt_for_paths` / `prompt_for_new_path`）、开机自启（Windows Run 键；其他平台与基线一致为空操作）、14d/25MB 滚动脱敏日志与打包导出、双清单 minisign 客户端自更新。
- **新增能力（基线 Tauri 版不具备）**：单实例与热启动深链转发、macOS `on_open_urls` 深链接收（Group 5 Issue 06）。

---

## 6. Group 6 实测基准与回归签收记录

- **Release 体积与启动基准（Windows x64，`gpui` 分支 `0.2.4`，`[profile.release]` `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`）**：
  - `target/release/yezi.exe`：`49,644,032` bytes（`47.34 MiB`）
  - `target/release/bundle/nsis/YeZi_0.2.4_x64-setup.exe`：`12,161,231` bytes（`11.60 MiB`，**达标** ADR-0001 `<= 15 MB`）
  - 冷启动至 Win32 `WaitForInputIdle`：`289 ms`（`0.29 s`，**达标** ADR-0001 `<= 1.8 s`）
  - 常驻工作集内存（`YEZI_DATA_DIR` 隔离环境）：初启空闲 `91.82 MiB`、2.6s 后台预热后 `126.17 MiB`（**未达标** `<= 80 MB`，超出 `11.82–46.17 MiB`；主因为 GPUI DirectX/Direct2D GPU 表面与字体/SVG 光栅缓存、Tokio 多线程运行时及内嵌 `catalog.json`/SQLite 缓冲区）
  - macOS / Linux 实机体积、冷启动、RSS 与 400 行滚动帧率待对应 CI / 平台机器实测补录。
- **治理与升级桥验证**：
  - `ADR-0036` 已发布并取代 `ADR-0001`；`CONTEXT.md`、`AGENTS.md`、`README*.md`、`CONTRIBUTING.md`、`docs/{count-display,notifications,logging}.md` 已同步为 `gpui` 分支现状（零死链）。
  - `parity-ledger.md` 视图账本（238 项）与测试账本（158 项）零 `todo` 行；§7 已刷新至 `main` `75eb5895`（`v0.2.7`）并登记全部跨分支同步闭环结论。
  - Tauri v0.2.4 脱敏数据库夹具（`crates/yezi-core/tests/fixtures/tauri_v0_2_4_sanitized.db`）经 `crates/yezi-core/tests/tauri_upgrade_bridge.rs` 验证 `v9`、`v10-main`（含 `install_scope` 无 `ui_prefs`）与 `v10-gpui`（含 `ui_prefs` 无 `install_scope`）三路径无损升级至 `v11`，全部领域数据可读、`ui_prefs` 与 `installed_apps.install_scope` 幂等收敛；`[app].channel` 保持 `"preview"`，待维护者执行实机升级桥验证后决定是否切换 `stable`。
