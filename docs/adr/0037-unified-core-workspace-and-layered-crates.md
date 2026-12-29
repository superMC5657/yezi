# ADR-0037: 统一核心工作区、双端薄壳与分层多 Crate 架构

- **状态**: 已采纳
- **日期**: 2026-12-12
- **关联**: [ADR-0034](0034-unified-config-layering-and-compile-locks.md), [ADR-0035](0035-unified-installer-and-inplace-update-engine.md), [ADR-0036](0036-gpui-native-frontend-architecture.md)

## 背景

YeZi 的原生 GPUI 客户端（`gpui` 分支）源自 Tauri 客户端（`main` 分支）的某次分叉。随着两端迭代，分别维护两份后端源码（`main:src-tauri/src/` 与 `gpui:crates/yezi-core/src/`）带来了三类结构性问题：

1. **后端行为漂移与归因困难**：人工同步不断在图标落盘、图片代理、Windows 目录解析与数据库版本号（v10/v11）上引入细微偏差；当 GPUI 出现体验问题时，难以区分源于前端还是后端漂移。
2. **单体编译瓶颈**：近 10 万行 Rust 后端与 Tauri 过程宏（`generate_context!`、`generate_handler!`）耦合在同一 `src-tauri` Crate 内，任意小改动都会触发全量重编与重链。
3. **跨端演进受限**：桌面专属能力（安装器、本地扫描器、自更新、窗口几何、桌面系统代理探测）与全平台通用能力（目录、详情、搜索、推荐、趋势、广场、Release 资产解析）混在单一模块树内，制约未来向 iOS / Android 扩展。

## 决策

### 1. 单一真相源（SSOT）与以 Tauri 为行为基线

- 将 Tauri 与 GPUI 收口到同一个 Cargo Workspace，**严禁在任何分支或目录维护第二份后端逻辑**。
- 业务算法、状态语义、目录解析（含 Windows `SHGetKnownFolderPath`）与持久化兼容一律以 `main`（Tauri 生产基线）为权威真源，吸收 `gpui` 侧经审计验证的纯解耦骨架（`CoreRuntime`、`EventHub` / `CoreEvent`、`services/facades`、结构化 `AppError`、`DownloadRegistry::snapshot` 及幂等 `v10→v11` Schema 迁移）。
- **严禁在 `yezi-core` 及下层共享 Crate 中引入 `#[cfg(feature = "tauri")]` 或 `#[cfg(feature = "gpui")]` 条件编译分叉**。

### 2. 双薄壳边界白名单（Thin Shell Contract）

`src-tauri`（包名 `yezi-tauri`）与 `crates/yezi-gpui`（包名 `yezi-gpui`）作为平等的 UI 薄壳，**禁止在各自 `Cargo.toml` 中直接声明 `rusqlite` 或 `reqwest`**。壳层仅允许承载以下 6 类路径差异：

1. **调用入口适配**：`src-tauri/src/commands.rs` 仅做 `#[tauri::command]` 参数解包与薄转发到 `yezi-core::services`；`yezi-gpui` 进程内经 `CoreRuntime` 门面调用。
2. **事件通道桥接**：共享核心经 `EventHub::emit(CoreEvent)` 广播，两端均经 `CoreEventStream` 订阅。信号补发、快照重建和保留帧的覆盖判断由共享核心负责。Tauri 通过 `apps/tauri/src-tauri/src/event_bridge.rs` 映射为 `yezi://*` 事件，其中 `yezi://icon-ready` 的 `icon` 保留远端 URL，`local_url` 可选。GPUI 直接消费强类型事件。载荷所有权和恢复顺序见 [ADR-0041](0041-core-event-ownership.md)。
3. **本地资源渲染与回退**：共享核心的图标/图片网关统一落盘并返回 `AppResult<PathBuf>`；GPUI 直接读取本地路径渲染；Tauri 壳层在 `src-tauri/src/icon_codec.rs` 内按目录白名单（`icons_dir` / `cache_dir`）将本地文件编码为 `data:` URI，落盘或编码失败时返回原 URL；`canonicalize`、读文件与 base64 编码在阻塞线程池执行，不占用异步运行时。
4. **原生窗口、系统对话框、单实例与深链入口**：`rfd` 文件选择、窗口句柄、协议注册入口归壳层，纯 URL 解析与几何校验归核心。
5. **客户端自更新执行**：GPUI 复用 `yezi-core` 的纯 Rust minisign 自更新（按生效通道拉取 `latest-preview*.json` 或 `latest*.json`）；Tauri 沿用 `tauri-plugin-updater`。
6. **启动引导与日志挂载**：共享核心经 `CoreRuntime::bootstrap(BootstrapOptions)` 引导（支持壳层注入 `channel`、`data_dir`、`cache_dir`、`log_dir` 与 `init_logger` 开关），兼容桌面默认目录、双通道隔离与移动端沙盒目录注入。

### 3. 无环分层 Crate 架构（兼顾编译提速与移动端扩展）

工作区按严格无环 DAG 划分为 13 个 Crate：

- **Layer 0 — `yezi-model`**：纯类型与策略快照底座（DTO、`coord`、`deeplink`、`license`、`icon_meta`、`image_sniff`、`runtime_policy`），零 DB/HTTP/Tokio/桌面 OS 依赖，源码零运行时 IO 与环境变量访问，编译期嵌入数据（如 `data/builtin-alternatives.json`）位于 crate 目录内。`runtime_policy` 是唯一的进程级可变状态：仅由 `yezi-net` 在合并内置 `config/yezi.toml` 和外部 `yezi.toml` 后写入标量策略快照，下层只读，使 `yezi-db` / `yezi-recommend` 不必依赖 `yezi-net`。
- **Layer 1 — `yezi-assets` / `yezi-net` / `yezi-scanner`**：
  - `yezi-assets`（全平台）：Release 资产分类、排序与校验和解析（零 DB/HTTP/Tokio）。
  - `yezi-net`（全平台）：配置中心（支持进程级通道注入 `set_process_channel`）、目录解析与迁移、滚动脱敏日志 `z_log`、代理与镜像、Forge HTTP 池、`EventHub`/`CoreEvent`、`RuntimeSignals` 与 minisign 验签（Windows 已知文件夹与注册表代理探测经 `cfg(windows)` 条件依赖隔离）。
  - `yezi-scanner`（纯桌面）：本地已装应用、快捷方式与 Node 全局包扫描匹配（零 DB/HTTP/Tokio）。
- **Layer 2 — `yezi-db`**：全平台 SQLite 持久层、幂等 Schema v11 与结构化 `AppError`/`AppErrorKind`（零 `tokio`/`reqwest`/`yezi-net`/桌面 OS 依赖，不直接触发事件总线）。
- **Layer 3 — `yezi-recommend` / `yezi-catalog` / `yezi-desktop` / `yezi-plugins`**：
  - `yezi-plugins`（桌面）只依赖工作区中的 `yezi-model` 与 `yezi-net`，管理包、授权、私有数据与受管 Bun。Core 注入正文提供者与事件接收者，两个壳通过 Core 调用。见 [插件信任边界](0042-plugin-trust.md)。
  - `yezi-recommend`（全平台）：本地亲和度画像、相似度评分与精选货架（零 `reqwest`/`tokio`/桌面 OS 依赖）。
  - `yezi-catalog`（全平台）：目录、详情、图标管道、OAuth、广场、趋势与画像同步（经 `CatalogHost` Trait 解耦，零桌面专属依赖）。
  - `yezi-desktop`（纯桌面）：安装/更新/卸载引擎（经 `InstallerHost` 解耦）、客户端自更新、窗口几何校验与材质判定、Windows 协议注册与按通道隔离的开机自启（集中隔离 `tar`/`xz2`/`winreg`/`windows-sys` 等桌面专属能力）。
- **Layer 4 — `yezi-core` + 双薄壳（`yezi-tauri` / `yezi-gpui`）+ `xtask`**：
  - `yezi-core`：`CoreRuntime`、`AppState`、`services/*`、`userdata/*` 统一编排门面。
  - `src-tauri`（`yezi-tauri`，bin `yezi`，默认 `stable` 通道，`com.yezi.app`）与 `crates/yezi-gpui`（`yezi-gpui`，bin `yezi-gpui`，默认 `preview` 通道，`com.yezi.app.preview`，编译期支持 `YEZI_GPUI_CHANNEL=stable` 切换）。

### 4. Workspace 命名、双通道隔离与单一配置源

- `config/yezi.toml`（基线 `channel = "stable"`）与 `assets/data/catalog.json` 作为前后端唯一配置/种子真源（Web 前端 `apps/tauri/src/config/projectConfig.ts` 直接读取内置配置）。
- 双端在数据目录（`com.yezi.app` vs `com.yezi.app.preview`）、外部 `yezi.toml`、开机自启注册表项（`YeZi` vs `YeZi Preview`）、单实例 IPC 端点与三平台安装包身份（Windows NSIS 产品名/卸载键、macOS `.app`/`CFBundleIdentifier`、Linux `.deb` 包名/`.desktop`/图标与 `target/.../bundle-gpui/<channel>/` 产物目录）全面隔离，互不覆盖；GPUI 安装后的可执行文件名按通道区分（`yezi-gpui` vs `yezi-gpui-preview`），使 Linux `/usr/bin` 路径与 Windows 安装器按映像名结束进程都只作用于本通道。
- 自动发布分轨运行：`.github/workflows/release-tauri.yml` 监听 `v*` 发布 Tauri 稳定版；`.github/workflows/release-gpui.yml` 只监听 `gpui-v*` 发布 GPUI 预览版并将双清单镜像至 `gpui-preview-latest`，拒绝 `v*` 标签与 `latest.json`/`latest-cn.json`，避免覆盖 Tauri 稳定版的更新清单与同名安装包。

## 后果

- **正面**：Tauri 与 GPUI 共享完全一致的后端行为，GPUI 体验问题可被确定性地隔离至前端/适配层；增量编译与多核并行编译速度显著提升；移动端核心边界在编译期即被锁定。
- **约束**：所有业务/数据/网络/存储变更必须优先落入共享核心 Crate 并通过双壳 Workspace CI（`cargo fmt`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`）与架构守卫测试。
