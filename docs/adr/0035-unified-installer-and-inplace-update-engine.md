# ADR-0035: 统一安装与原位更新引擎（`crates/yezi-core/src/installer/`）

- **状态**: 已采纳
- **日期**: 2026-12-06
- **关联**: [ADR-0004](0004-streaming-installer-and-checksum-verification.md), [ADR-0028](0028-inverted-index-and-boundary-safe-local-app-matching.md), [ADR-0033](0033-custom-scan-paths-and-node-package-manager-lifecycle.md), [ADR-0036](0036-gpui-native-frontend-architecture.md)

## 背景

YeZi 支持两类生命周期来源迥异的应用：一类是用户在 YeZi 内直接全新安装的系统安装包与自管便携目录；另一类是用户本机既有软件（系统安装器、独立的便携目录、放进共用 `D:\bin` / `tools` 等目录的单文件 CLI、外部 `.app` / `.AppImage`，以及 Scoop / Homebrew / Flatpak / Snap / Nix / Node 全局包）通过存量扫描纳入管理。

若下载选包与安装落盘逻辑按“是否为全新安装”各自独立决策，容易出现四类结构性失真：
1. 对存量便携应用或共用 `bin` 中的单文件 CLI 触发更新时，错选安装向导并在 YeZi 自管 `yezi-apps` 目录旁路重复安装，导致系统存在双份副本与旧路径过期；
2. 缺乏所有权边界模型，卸载时可能误删存量外部软件目录，或覆盖独立目录中的用户配置与数据文件；
3. Windows 单文件 CLI `.exe` 在命名分类阶段难以区分“独立命令行工具”与“GUI 安装向导”，导致 CLI 资产被误当成 `SetupExe`；
4. 安装、更新、卸载、下载与平台适配若散落于服务层与多个零散执行器模块，跨阶段策略无法作为单一内聚组件演进与测试。

## 决策

### 1. 单组件收口架构（`crates/yezi-core/src/installer/`）

安装、原位更新、卸载与受控下载的领域模型与全部编排收口为单一业务组件 `crates/yezi-core/src/installer/`。`crates/yezi-core/src/services/installer_*.rs` 是 `InstallerFacade` 背后的薄服务层，只做 `app_id` 校验、参数规范化与运行时信号作用域绑定，不持有任何安装域分支逻辑：
- **`InstallEngine`（`engine.rs`）**：统一入口 `install_or_update` 与 `uninstall`，维护大小写归一的并发操作互斥锁 `InstallLockRegistry`。调用方以强类型 `InstallRequest`（`app_id` / `asset_name` / `custom_install_dir` / `allow_unverified` / `InstallMode`）提交，`InstallMode` 取 `Install` / `Update` / `Auto`（`Auto` 按是否已有安装记录推断）。
- **规划引擎（`plan.rs`）**：纯函数管线 `inspect_existing_layout` → `select_asset_for_plan` → `resolve_exe_disposition` → `build_install_plan`，决定安装策略、目标作用域与资产形态约束。
- **原子原位与便携执行（`inplace.rs`、`portable.rs`）**：承接文件级原子替换、归档内单文件精确提取、外部独立目录安全覆盖与自管便携目录清单差分。
- **二进制结构嗅探（`pe_sniff.rs`）**：纯静态 PE32/PE32+ 解析与 NSIS / Inno Setup / WiX Burn / Squirrel / Velopack / InstallShield / 自解压签名字节探测。
- **跨平台系统包与束适配（`platform/{mod,windows,macos,linux}.rs`）**：收口 Windows MSI / Setup EXE / MSIX，macOS `.dmg` / `.app` 归档 / `.pkg`，Linux `.deb` / `.rpm` / `.AppImage`。
- **受控下载与卸载（`download.rs`、`uninstall.rs`、`managed.rs`、`node_pm.rs`）**：复用流式 SHA-256 校验、镜像回退、`unverified-asset-required` 门禁及按 `InstallScope` 分流的卸载语义。

GPUI 端 `AppStore`（`crates/yezi-gpui/src/stores/app_store/install.rs`）按入口语义构造 `InstallRequest`：已安装应用的单条更新、批量更新、门禁确认重试与「下载」分页的更新重试一律传 `InstallMode::Update`，首次安装与 `yezi://install/{id}` 深链传 `InstallMode::Install`。

### 2. 安装归属域模型（`InstallScope`）与 SQLite Schema v11

`InstalledApp` 模型与 SQLite `installed_apps` 表持有 `install_scope` 字段，显式区分五类所有权边界；缺失该字段的存量记录在运行期由 `plan::infer_legacy_scope` 无损推断：

| `InstallScope` 值 | 所有权含义 | 更新落点 | 卸载行为 |
| --- | --- | --- | --- |
| `yezi_portable` | YeZi 自管便携隔离目录（`portable_dir/<app>/`） | 依据 `.yezi-manifest.json` 原位升级并清陈旧托管文件，保留用户配置与数据 | 整目录删除 + 清理自建快捷方式 |
| `external_inplace` | 本机既有外部单文件、外部独立便携目录、外部 `.app` / `.AppImage` | 同路径/同目录原位原子替换或安全覆盖，保留原路径与原文件名 | 拒绝自动删文件，提示用户自行移除 |
| `system_installer` | 系统级安装包（MSI / Setup EXE / MSIX / PKG / DEB / RPM） | 通过系统安装器原位升级，成功后核验路径与版本变化 | 调起官方卸载程序或系统卸载命令 |
| `macos_app` | YeZi 落盘管理的 `/Applications` 或 `~/Applications` `.app` 包 | 同父目录 `.app` 备份回滚替换 | 移除 `.app` 束，保留用户偏好数据 |
| `node_pm` | 由 npm / pnpm / yarn / bun 全局托管的 CLI 包 | 零 GitHub 下载，直接委托原包管理器原地升级 | 委托原包管理器执行卸载 |

存量扫描纳管（`system_import`）的记录由 `InstallScope::for_system_import` 判定：带官方卸载命令归 `system_installer`，否则归 `external_inplace`。

`CURRENT_USER_VERSION = 11`。已发布的 `user_version = 10` 数据库存在两种布局：Tauri v0.2.5–v0.2.7 在 v10 增加了 `installed_apps.install_scope`，GPUI preview 在 v10 增加了 `ui_prefs` 表。`migrate_v10_to_v11` 幂等确保二者同时存在，基底 DDL 同时声明二者并对存量表调用幂等 `ensure_column`；`crates/yezi-core/tests/tauri_upgrade_bridge.rs` 覆盖 v9 → v11 与两种 v10 → v11 的升级路径。

### 3. Windows `.exe` 双阶段分类与 PE 静态嗅探

1. **阶段 1/2 命名与跨平台交叉识别（`release_assets::single`）**：
   - 明确携带 `-portable.exe` / `_portable.exe` 标记的资产直接判为 `PortableBinary`；
   - 其他未带明确安装向导词（如 `setup` / `install` / `installer` / `uninst`）的 Windows `.exe`，在同 Release 存在去除 OS/扩展名词干相同的 Unix `PortableBinary`（如 `foo-linux-amd64` 对应 `foo-windows-amd64.exe`）时提升为 `PortableBinary`，否则暂归 `SetupExe`。
2. **下载后静态 PE 二次甄别（`pe_sniff.rs` + `plan::resolve_exe_disposition`）**：
   - 下载并完成 SHA-256 校验后，在执行前零子进程读取 PE 头 `Subsystem` 与签名特征：
   - 命中 NSIS / Inno / WiX Burn / Squirrel / Velopack / InstallShield / Sfx 等安装器签名恒归 `ExternalInstaller`；
   - 更新场景下既有布局为便携/外部原位且原资产无安装器特征时，若 PE 为控制台子系统（`IMAGE_SUBSYSTEM_WINDOWS_CUI = 3`）且无安装器签名，确定为独立二进制 `StandaloneBinary`（以原位原子替换执行，不拉起子进程）。

### 4. 更新资产亲和（Asset Affinity）与 Fail-Closed 策略

- **形态同族优先**：在 `Update` 模式下，`select_asset_for_plan` 对既有布局（如 `ExternalSingleBinary`、`ExternalDedicatedDir`、`YeziPortableDir`、`MacAppBundle`、`LinuxAppImage`）偏好便携归档或单文件资产；当新 Release 同时提供安装向导（如 `-setup.exe`）与单文件 CLI / 便携 ZIP 时，更新场景优先选择单文件 CLI 或 ZIP 归档，防止安装向导写向默认位置产生双份安装。
- **Fail-Closed 拦截**：若用户未显式切包（`asset_name` 为空）而新 Release 仅剩安装向导，且当前布局为便携或外部原位形态，规划期直接返回 `IncompatibleUpdateFormat` 并中止下载，严禁悄然旁路安装到 `yezi-apps` 或触发额外向导。下载后经 PE 嗅探才确认为安装器的同类情形同样在规划阶段拒绝。
- **外部包管理器零网络护栏**：`inspect_existing_layout` 通过路径段与符号链接解析识别 Scoop、Homebrew、Flatpak、Snap、Nix 受管路径；在 `Update` 模式下未显式切包时零 HTTP 请求直接拦截（`BlockedByExternalPm`），并给出原生升级命令提示（如 `scoop update <pkg>`、`brew upgrade <pkg>`、`flatpak update`）。

### 5. 终态快照与取消语义

- **下载注册表终态**：下载完成后的每一步（PE 嗅探、规划、执行、落库）的结果都经 `record_install_outcome` 写回 `DownloadRegistry`：成功记为 `verified` / `completed_unverified`，失败记为 `error`，快照不会停留在下载器写下的中间状态。
- **结构化取消**：用户取消下载（`DOWNLOAD_CANCELLED_MARKER`）或关闭外部安装向导（MSI `1602`、Setup / MSIX 中止退出码）以 `AppError::Cancelled` 返回，调用方按错误类型而非文案区分取消与失败。

### 6. 对 ADR-0004 的显式修订

本 ADR 对 [ADR-0004](0004-streaming-installer-and-checksum-verification.md) 的多平台执行条款作如下修订，其余 SHA-256 流式零信任校验与仅下载规范保持不变：
1. **Windows `portable_binary` 支持**：不再限制 `portable_binary` 仅在 Linux/macOS 可装；独立 Windows CUI/便携 `.exe` 支持在共用目录原位原子替换、自管便携目录放置及保留原始文件扩展名。
2. **便携应用落点**：全新安装仍解压至 YeZi 自管便携目录；已纳管的外部便携应用（`external_inplace`）在其原有路径原位更新，不再迁入自管目录。
3. **Linux RPM 原位升级命令**：将 `pkexec rpm -i` 修订为 `pkexec rpm -U`（同时覆盖全新安装与已存在包的原位升级），并通过 `rpm -q --queryformat %{VERSION}` 与 `dpkg-query -W -f=${Version}` 辅助安装后版本核验。
4. **Linux `.AppImage` 受管放置与原位更新**：`AppImage` 不再直接拉起运行作为安装手段；全新安装原子放置到 `portable_dir/<app>/<name>.AppImage` 并置可执行位（保留既有文件扩展与路径特征，升级时原位原子替换 `~/Applications` 或自定义目录中的原 `.AppImage` 文件）。
5. **macOS `.dmg` 与 `.app` 归档回退及原位替换**：`.dmg` 与 `.app.tar.gz`/`.app.zip` 共享统一 `.app` 束原子替换流程；全新安装优先写入 `/Applications`，无写入权限时自动回退至 `~/Applications`；更新外部或自管 `.app` 时严格在其既有父目录原位替换并留存旧束备份以便失败回滚。

### 7. 原位原子放置、目录安全边界与清单保护

- **共享/受保护目录防污染**：`is_shared_or_protected_dir` 识别盘符根、系统目录、用户主目录、`Desktop` / `Downloads` / `Applications`、`bin` / `sbin` / `shims` / `scripts` / `tools` 与含其他无关可执行文件的混合目录。处于共享目录的单文件工具仅允许替换目标文件本身（从 ZIP/Tarball 提取时通过 `extract_single_binary_for_inplace` 仅取出单一匹配二进制到同目录临时文件后原子换入，绝不把归档内附带说明文件或其它二进制散落到共享目录）。
- **外部独立目录安全覆盖**：非共享的外部独立目录通过 `overlay_external_dedicated_dir` 在同盘 `.yezi-overlay-*` 暂存，仅覆写归档中出现的文件，永不删除目录内已有的用户配置文件（如 `config.yaml`）或数据子目录（如 `data/`）；文件被占用时执行有限重试，失败按备份回滚。
- **自管便携清单（`.yezi-manifest.json`）**：YeZi 自管目录内落盘 `.yezi-manifest.json` 记录本次部署的文件相对路径集合；后续便携目录升级仅移除旧清单有而新包已移除陈旧的托管文件，未登记的用户新增配置与数据文件完整保留；桌面快捷方式按 `CreateIfMissing` / `RefreshExistingOnly` / `Never` 三态策略受控维护。

## 权衡与后果

- **正面**：存量工具（包括共用 `bin` CLI、外部便携目录、`~/Applications` 应用及外部包管理器软件）拥有统一、可预测且可静默失败边界的升级路径；外部安装器执行入口以 `EngineEnv` 注入，全引擎可脱离网络、UI 与真实系统安装程序，在临时目录及本地测试服务下完成端到端集成回归测试。
- **代价与约束**：`InstallScope` 与两阶段分类引入了较严格的 fail-closed 拦截（如跨形态更新须用户手动切包），并且外部原位应用由引擎拒绝自动卸载以换取不误删外部目录的安全保证。
