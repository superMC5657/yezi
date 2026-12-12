# ADR-0036: 采用纯 Rust Cargo Workspace（`yezi-core` + `yezi-gpui`）原生桌面架构

- **状态**: Accepted
- **日期**: 2026-12-07
- **决策者**: 架构与产品团队
- **替代**: [ADR-0001](0001-tauri2-and-react-fluent-architecture.md)

## 上下文

[ADR-0001](0001-tauri2-and-react-fluent-architecture.md) 采用 Tauri 2 + React 19 WebView 架构构建 YeZi 桌面端。随着业务演进，WebView 进程开销、跨语言 JSON-IPC 序列化、`data:`/`asset:` 图标转码与双技术栈维护成本逐步成为瓶颈。为进一步降低内存占用与安装包体积、消除 IPC 边界错配风险，并让前后端共享同一套强类型领域模型，决定在 `gpui` 分支转向纯 Rust 原生桌面架构。

## 决策

1. **纯 Rust Cargo Workspace**：
   - 桌面端由 Tauri 2 + React 19 WebView 迁至纯 Rust Workspace：[`crates/yezi-core`](../../crates/yezi-core/Cargo.toml)（零 UI 依赖的核心业务引擎）与 [`crates/yezi-gpui`](../../crates/yezi-gpui/Cargo.toml)（基于 `gpui` + `gpui-component` 的原生桌面端，产物二进制 `yezi`），以及 [`xtask`](../../xtask/Cargo.toml) 发版自动化工具链。
   - `gpui` 分支彻底移除 `src/` React 前端、`src-tauri/` Tauri 壳、`Live Demo`（`src/demo/`、`vite.demo.config.ts`、`deploy-demo.yml`）及全部 Node 工具链（`package.json`、`pnpm-*`、`scripts/*.mjs`）；`Live Demo` 仍由 `main` 分支的 Tauri 版提供。

2. **进程内强类型调用与事件总线**：
   - `yezi-gpui` 经 `CoreRuntime` 门面直接调用 `yezi-core` 异步/同步服务，消除 JSON-IPC 边界与命令名对齐风险；
   - 原 Tauri 后端事件收敛为强类型 `CoreEvent`（10 个变体）经 `EventHub` 广播，订阅滞后（`RecvError::Lagged`）时通过 `CoreRuntime::resync_snapshot()` 重建权威状态；进程内 UI 联动使用强类型 `AppEvent`（9 个变体，含驱动列表自动分页的 `ViewNearBottom`）。

3. **本地路径图标与 `ui_prefs` 持久化**：
   - 保持 ADR-0025 零直连红线，以本地绝对磁盘路径（`IconStore` / `AssetImageCache`）替代 WebView `data:` / `asset:` URL；
   - 原 WebView `localStorage` 状态迁入 SQLite 独立表 `ui_prefs`（与业务配置 `user_settings` 及数据备份导入导出白名单物理隔离）。

4. **纯 Rust 基础设施与系统能力**：
   - **主题与矢量资产**：保留 D4 Linear 去彩单色设计体系，以 `crates/yezi-gpui/src/theme/palette.rs` 为色值唯一真源，全站使用嵌入式单色 SVG 资产（`YeziAssets`）；列表卡片图标框统一为 `AppIconFrameSize::Md`（36×36）。
   - **日志与自更新**：采用独立纯 Rust 滚动脱敏日志（`yezi_core::z_log`，14 天 / 25MB 裁剪，单文件 5MB 滚动）与纯 Rust minisign 自更新引擎（`yezi_core::self_update`，沿用基线双清单 Schema 与公钥）。
   - **单实例与深链**：新增基于本地命名管道 / Unix Socket 的单实例互斥锁、热启动 `yezi://` 7 路由深链转发与 macOS `on_open_urls` 接收；文件与目录选择采用 GPUI 原生 `prompt_for_paths` / `prompt_for_new_path`。

5. **打包发布与双通道兼容升级桥**：
   - `cargo xtask`（`icons` / `sign` / `bundle` / `latest-json` / `bump` / `release`）取代 `tauri build` / `tauri icon` / `tauri signer` 及 Node 发版脚本，生成 Windows NSIS（无 WebView2 与 `nsis_tauri_utils` 依赖；仓库根存在 `LICENSE` 时启用 `MUI_PAGE_LICENSE` 许可页）、macOS `.app.tar.gz` + `.dmg` 与 Linux `.AppImage` + `.deb` 及 minisign `.sig`；
   - 通过 `config.toml` `[app].channel`（默认 `preview`，纳入 `[compile_locks]`）隔离测试阶段与 Tauri 稳定版的数据目录（`com.yezi.app.preview` vs `com.yezi.app`）、`yezi://` 协议注册与更新清单（`latest-preview*.json` vs `latest*.json`）；
   - 数据库 `CURRENT_USER_VERSION = 11`：Tauri v0.2.4 库为 `user_version = 9`，首次启动经 `migrate_v9_to_v10`（幂等建 `ui_prefs` 表）与 `migrate_v10_to_v11`（幂等补齐 `installed_apps.install_scope`，见 [ADR-0035](0035-unified-installer-and-inplace-update-engine.md)）后盖章 v11，既有表结构与数据不变（`crates/yezi-core/tests/tauri_upgrade_bridge.rs` 以脱敏 v0.2.4 夹具及两种 v10 布局验证）；`channel = "stable"` 切换后可沿同一安装身份与升级清单完成 Tauri → GPUI 无感覆盖升级。

## 后果

- **正面**：消除 WebView 运行时与 IPC 序列化开销；编译期类型检查贯穿服务门面、事件与 UI Store；CI/CD 与构建工具链收敛为纯 Cargo，开发与发布无需 Node 环境。
- **权衡与约束**：Windows 边缘交互、IME 输入与文本渲染完全依赖 `gpui` / `gpui-component` 能力；`main` 分支的 Tauri 版与 `gpui` 分支并存期间，前端功能变更需在两个分支间人工对齐。
