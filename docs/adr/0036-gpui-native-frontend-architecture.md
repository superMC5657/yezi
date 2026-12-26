# ADR-0036: 采用纯 Rust Cargo Workspace（`yezi-core` + `yezi-gpui`）原生桌面架构

- **状态**: 部分被 [ADR-0037](0037-unified-core-workspace-and-layered-crates.md) 演进（统一双壳工作区、产物名 `yezi-gpui` 与参数注入式通道隔离见 ADR-0037）
- **日期**: 2026-12-07
- **决策者**: 架构与产品团队
- **关联**: [ADR-0001](0001-tauri2-and-react-fluent-architecture.md)（Tauri 稳定版壳并存）

## 上下文

[ADR-0001](0001-tauri2-and-react-fluent-architecture.md) 采用 Tauri 2 + React 19 WebView 架构构建 YeZi 桌面端。随着业务演进，WebView 进程开销、跨语言 JSON-IPC 序列化、`data:`/`asset:` 图标转码与双技术栈维护成本逐步成为瓶颈。为进一步降低内存占用与安装包体积、消除 IPC 边界错配风险，并让前后端共享同一套强类型领域模型，决定在 `gpui` 分支转向纯 Rust 原生桌面架构。

## 决策

1. **纯 Rust 原生前端（统一工作区布局见 ADR-0037）**：
   - `crates/yezi-gpui`（基于 `gpui` + `gpui-component` 的原生桌面端，产物二进制 `yezi-gpui`）与 `src-tauri`（`yezi`）同驻根 Cargo Workspace，共用 `crates/yezi-core` 及下层分层后端与 [`xtask`](../../xtask/Cargo.toml) 发版自动化工具链；默认经参数注入运行于 `preview` 通道（`com.yezi.app.preview`，安装包产品名 `YeZi Preview`），与 Tauri `stable` 通道并存隔离。

2. **进程内强类型调用与事件总线**：
   - `yezi-gpui` 经 `CoreRuntime` 门面直接调用 `yezi-core` 异步/同步服务，消除 JSON-IPC 边界与命令名对齐风险；
   - 原 Tauri 后端事件收敛为强类型 `CoreEvent`（10 个变体）经 `EventHub` 广播，订阅滞后（`RecvError::Lagged`）时通过 `CoreRuntime::resync_snapshot()` 重建权威状态；进程内 UI 联动使用强类型 `AppEvent`（9 个变体，含驱动列表自动分页的 `ViewNearBottom`）。

3. **本地路径图标与 `ui_prefs` 持久化**：
   - 保持 ADR-0025 零直连红线，以本地绝对磁盘路径（`IconStore` / `AssetImageCache`）替代 WebView `data:` / `asset:` URL；
   - 原 WebView `localStorage` 状态迁入 SQLite 独立表 `ui_prefs`（与业务配置 `user_settings` 及数据备份导入导出白名单物理隔离）。

4. **纯 Rust 基础设施与系统能力**：
   - **主题与矢量资产**：外观遵循 D4 单色设计体系（现行规则见 [ADR-0040](0040-neutral-flat-interface.md)），以 `crates/yezi-gpui/src/theme/palette.rs` 为色值唯一真源，全站使用嵌入式单色 SVG 资产（`YeziAssets`）；列表卡片图标框统一为 `AppIconFrameSize::Md`（36×36）。
   - **日志与自更新**：采用独立纯 Rust 滚动脱敏日志（`yezi_core::z_log`，14 天 / 25MB 裁剪，单文件 5MB 滚动）与纯 Rust minisign 自更新引擎（`yezi_core::self_update`，沿用基线双清单 Schema 与公钥）。
   - **单实例与深链**：新增基于本地命名管道 / Unix Socket 的单实例互斥锁、热启动 `yezi://` 7 路由深链转发与 macOS `on_open_urls` 接收；文件与目录选择采用 GPUI 原生 `prompt_for_paths` / `prompt_for_new_path`。

5. **打包发布与双通道兼容升级桥**：
   - GPUI 端以 `cargo xtask`（`icons` / `sign` / `bundle` / `latest-json` / `bump` / `release`）完成打包签名，不依赖 `tauri build` / `tauri icon` / `tauri signer` 及 Node 发版脚本，生成 Windows NSIS（无 WebView2 与 `nsis_tauri_utils` 依赖；仓库根存在 `LICENSE` 时启用 `MUI_PAGE_LICENSE` 许可页）、macOS `.app.tar.gz` + `.dmg` 与 Linux `.AppImage` + `.deb` 及 minisign `.sig`；
   - `config/yezi.toml` 的 `[app].channel` 基线为 `stable`，由 `[compile_locks]` 锁定。GPUI 壳默认注入 `preview`，与 Tauri 稳定版隔离数据目录（`com.yezi.app.preview` vs `com.yezi.app`）、单实例与更新清单（`latest-preview*.json` vs `latest*.json`）；
   - 两个通道共享 `yezi://` 深链。Windows 的两个 NSIS 安装器在安装后和移除主程序前调用本程序的协议维护入口，与发布版启动共用 `yezi-desktop` 的注册逻辑和跨进程锁。调试构建不注册。Preview 保留可用的正式版关联，修复缺失的协议标记和失效或指向调试构建的命令。卸载时仅处理仍指向自身的用户级关联，优先移交给另一已安装通道。查询出错时保留原关联。GPUI 的 macOS 与 Linux 包声明协议支持，由系统选择处理程序；
   - 数据库 `CURRENT_USER_VERSION = 11`：Tauri v0.2.4 库为 `user_version = 9`，首次启动经 `migrate_v9_to_v10`（幂等建 `ui_prefs` 表）与 `migrate_v10_to_v11`（幂等补齐 `installed_apps.install_scope`，见 [ADR-0035](0035-unified-installer-and-inplace-update-engine.md)）后盖章 v11，既有表结构与数据不变（`crates/yezi-core/tests/tauri_upgrade_bridge.rs` 以脱敏 v0.2.4 夹具及两种 v10 布局验证）；`channel = "stable"` 切换后可沿同一安装身份与升级清单完成 Tauri → GPUI 无感覆盖升级。

## 后果

- **正面**：消除 WebView 运行时与 IPC 序列化开销；编译期类型检查贯穿服务门面、事件与 UI Store；GPUI 端的构建与发布为纯 Cargo，无需 Node 环境。
- **权衡与约束**：Windows 边缘交互、IME 输入与文本渲染完全依赖 `gpui` / `gpui-component` 能力；Tauri 与 GPUI 双壳共用同一后端（ADR-0037），界面层功能变更需在两个壳层分别落地。
