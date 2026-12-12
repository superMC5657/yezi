# Feature Spec: 双端统一核心工作区、分层 Crate 架构与双通道隔离

> 变更基线：`main` (`52d10d87`) → `feat/unified-core-workspace`（参考分支 `gpui` `dbd94dd5`，分叉点 `b9820787`）
> 关联文档：`docs/adr/0037-unified-core-workspace-and-layered-crates.md`、`CONTEXT.md`、`AGENTS.md`

---

## 1. 核心目标

1. **后端单一真相源（SSOT）**：将 Tauri 与 GPUI 收拢至同一根 Cargo Workspace，共用同一套分层后端，严禁在共享后端 Crate 中使用 `#[cfg(feature = "tauri")]` 或 `#[cfg(feature = "gpui")]` 条件分叉。
2. **以 Tauri `main` 为权威行为基线**：业务算法、目录解析与失败回退语义以 `main` (`52d10d87`) 为真源，同时吸收 `gpui` 分支正向的运行时基础设施与独立 Bugfix。
3. **无环分层 Crate DAG 与移动端边界**：拆分原 `src-tauri` 单块后端为职责清晰的 9 个分层 Crate；下层全平台通用 Crate 严禁反向依赖桌面专属库（安装器、扫描器、Windows 注册表、归档解压等），为后续 iOS / Android 复用保留干净边界。
4. **双端独立通道与产物名**：通过壳层参数注入而非编译分叉，实现 Tauri 默认 `stable`（产物 `yezi`，目录 `com.yezi.app`）与 GPUI 默认 `preview`（产物 `yezi-gpui`，目录 `com.yezi.app.preview`）并存隔离。

---

## 2. 分层架构与依赖边界（12 Crates）

```text
Layer 4 — Thin UI Shells & Tooling
├── src-tauri        (pkg: yezi-tauri, lib: yezi_lib, bin: yezi)
├── crates/yezi-gpui (pkg: yezi-gpui,  bin: yezi-gpui)
└── xtask            (pkg: xtask)

Layer 4 — Unified Backend Facade
└── crates/yezi-core      CoreRuntime, AppState, services/*, userdata/*（透明 pub use 所有下层）

Layer 3 — Domain & Desktop Execution
├── crates/yezi-catalog   [全平台] github, icons, repositories, oauth, launchpad, trends, recommend::sync（经 CatalogHost Trait 解耦）
├── crates/yezi-recommend [全平台] 本地亲和度画像、精选货架、相似推荐
└── crates/yezi-desktop   [纯桌面] installer（经 InstallerHost Trait 解耦）, self_update, window_size, 协议注册, Windows 开机自启

Layer 2 — Persistence
└── crates/yezi-db        [全平台] rusqlite Database, 幂等 Schema v11, Queries, AppError/AppErrorKind

Layer 1 — Infrastructure & Local Scanner
├── crates/yezi-net       [全平台] config, app_dirs, z_log, proxy, mirror, forge HTTP, EventHub/CoreEvent, RuntimeSignals, minisign_util
├── crates/yezi-assets    [全平台] Release 资产解析与排序
└── crates/yezi-scanner   [纯桌面] 本地已装应用与 Node 全局包扫描匹配

Layer 0 — Pure Types & Helpers
└── crates/yezi-model     [全平台] DTO, coord, deeplink 解析, version 比较, image_sniff, catalog/launchpad/icon 纯模型
```

### 硬边界约束
- **所有后端 Crate**：禁止依赖 UI/壳层库（`tauri*`、`gpui*`、`rfd`），禁止出现 `tauri`/`gpui` 特性分叉。
- **全平台通用 Crate**：
  - `yezi-model`、`yezi-assets`：零 DB / HTTP / Tokio / 桌面 OS 依赖。
  - `yezi-net`：零 `rusqlite` / `yezi-scanner` / `yezi-desktop` / `tar` / `xz2`。
  - `yezi-db`：零 `tokio` / `yezi-scanner` / `yezi-desktop` / 桌面 OS / 归档依赖；不直接触发事件总线，由上层 `services/` 显式通知。
  - `yezi-recommend`：零 `reqwest` / `tokio` / 桌面依赖。
  - `yezi-catalog`：零 `yezi-scanner` / `yezi-desktop` / 桌面 OS / 归档依赖。
  - `yezi-core`：不直接依赖 `windows-sys` / `winreg` / `tar` / `xz2`。
  - `yezi-scanner`：零 `rusqlite` / `reqwest` / `tokio`。
- **双端薄壳**：
  - `src-tauri` 与 `crates/yezi-gpui` 仅通过 `yezi-core` 门面调用后端，严禁直接依赖 `rusqlite`、`reqwest` 或 8 个内部子 Crate。
  - `src-tauri/src/` 仅保留 7 个薄桥接文件：`commands.rs`、`event_bridge.rs`、`icon_codec.rs`、`lib.rs`、`main.rs`、`window_size.rs`、`z_log.rs`。
  - 既有 Tauri IPC 命令名、`camelCase` 请求键、`snake_case` 响应/事件字段与 Web 前端保持 100% 向后兼容。

---

## 3. 行为真源与核心裁决

### 3.1 3 项 P0 差异裁决
1. **图标流式补探与事件桥接**：
   - `yezi-catalog::icons` 统一在单飞落盘层（`cache_icon_url_shared_hit`）补齐落盘失败单次重试与脱敏告警日志，`CoreEvent::IconReady` 同时携带本地路径 `path`（GPUI 直接读盘）与远端 `url`（Tauri 沿用 `main` 原契约 `yezi://icon-ready { id, icon, level, via, context }` 透传远端 URL，保持前端 `iconStore.ts` `admitRemoteHit` 低 level 优先逻辑不变）。
   - `src-tauri/src/icon_codec.rs` 负责其余本地图标/资产路径转 `data:` URI，且仅允许读取白名单目录（`icons_dir` / `cache_dir`）内的合法图片文件。
2. **图片与动态徽章缓存网关**：
   - 核心 `github::asset_fetch` 统一落盘（含 `assets-dynamic/` 5 分钟临时目录）并返回 `AppResult<PathBuf>`。
   - Tauri 壳层将 `Ok(PathBuf)` 转为 `data:` URI，**`Err` 时按 `main` 旧行为回退原始 URL**；GPUI 壳直接消费本地路径、失败回退占位。
3. **Windows 配置目录解析与移动端沙盒预留**：
   - `yezi-net::app_dirs` 恢复 `main` 的 Win32 `SHGetKnownFolderPath(FOLDERID_RoamingAppData)` 优先路径（失败回退 `%APPDATA%`），同时保留通道标识后缀与单测环境变量注入。
   - `BootstrapOptions` 增加 `cache_dir: Option<PathBuf>`，供移动端注入独立缓存沙盒目录。

### 3.2 保留的 GPUI 运行时基础设施与 Bugfix
- **运行时与事件**：`CoreRuntime::bootstrap`、`RuntimeSignals`（实例隔离）、`EventHub`（10 类 `CoreEvent`）、`resync_snapshot` 滞后重同步。
- **状态机与错误模型**：强类型 `DownloadState`、`DownloadRegistry::snapshot`、`record_install_outcome`、结构化 `AppErrorKind`（保持 `unverified-asset-required:` 兼容文案）。
- **数据库兼容**：幂等 `Schema v10 → v11`（同时兼容历史 `install_scope` 与 `ui_prefs` 两种 v10 布局）。
- **独立纯 Rust 能力与修复**：`self_update/`（minisign 验签与三平台自更新）、`z_log` 滚动轮转、`window_size` 纯几何校验、`config/template.rs`、`readme_fetch` 空坐标污染修复、`image_sniff` 动态徽章后缀修复、`deeplink::build_collection_deeplink`、图标写盘移出 DB 锁外。

---

## 4. 双通道隔离与可执行文件命名

### 4.1 壳层参数注入式双通道
- 根 `config.toml` 固定默认基线 `[app].identifier = "com.yezi.app"`、`channel = "stable"`。
- `BootstrapOptions` 增加 `channel: Option<String>` 与 `with_channel()`；`CoreRuntime`、`resolve_app_data_dir`、协议注册与 `self_update` 统一以生效通道为真源：
  - **Tauri（默认 `stable`）**：数据目录 `com.yezi.app`，允许注册 `yezi://` 协议，更新清单走 `latest.json`。
  - **GPUI（默认 `preview`，编译期可用 `YEZI_GPUI_CHANNEL=stable` 切换）**：数据目录 `com.yezi.app.preview`（Windows `%APPDATA%\com.yezi.app.preview`、macOS `~/Library/Application Support/com.yezi.app.preview`、Linux `~/.config/com.yezi.app.preview`），强制跳过 `yezi://` 协议注册，单实例 IPC（Windows 命名管道 / Unix Socket）按通道与数据目录独立隔离，客户端自更新读 `CoreRuntime.channel` 拉取 `latest-preview.json`。
- `xtask bundle` / `xtask release` 支持 `--channel preview|stable`（默认 `preview`），并在构建 `yezi-gpui` 时传递 `YEZI_GPUI_CHANNEL` 保证二进制与安装包元数据一致。

### 4.2 可执行文件产物名
- **Tauri**：`src-tauri/Cargo.toml` 声明 `default-run = "yezi"`、`[[bin]] name = "yezi"`，输出 `yezi.exe`（Unix 下 `yezi`）。
- **GPUI**：`crates/yezi-gpui/Cargo.toml` 声明 `[[bin]] name = "yezi-gpui"`，输出 `yezi-gpui.exe`（Unix 下 `yezi-gpui`），并同步更新 `crates/yezi-gpui/build.rs`（Windows 8 MiB 主线程栈链接参数与 `OriginalFilename`）、`xtask` 与 `packaging/`（NSIS、macOS `.app`、Linux `.desktop`/AppImage/deb）。

### 4.3 发布与版本同步适配
- 根 `Cargo.toml` 为 Workspace 真源，同步更新 `.github/workflows/ci.yml`、`.github/workflows/release-tauri.yml`（根 `target/release/bundle/...` 路径）与 `scripts/bump-version.mjs`（同步 `[workspace.package]` 与全部 12 个 Workspace 成员锁版本）。

---

## 5. 范围边界与非目标（Out of Scope）

- **`crates/yezi-gpui/` 视图与前端代码属于原样迁入**：相对 `gpui` (`dbd94dd5`)，除 7 个接入点（产物名 `yezi-gpui`、`preview` 通道注入及对应 `BootstrapOptions` 测试字段对齐，合计 `+75/-16` 行）外，其余 GPUI 前端 UI 代码未做改动，不纳入本轮需求变更与体验修复范围。
- **不改动 Web 前端与既有 Tauri IPC 契约**：保持 `src/` 业务逻辑与既有命令名/参数/事件格式不变。
- **暂不拆离 `yezi-core` 顶层桌面编排服务**：留待 iOS / Android 正式立项时按移动端真实接口切分。
