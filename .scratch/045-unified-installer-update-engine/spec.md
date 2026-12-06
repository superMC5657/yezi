# Feature Spec: 统一跨平台安装与原地更新引擎（Unified Installer & In-Place Update Engine）

> 状态：Ready for Implementation
> 关联契约：`CONTEXT.md`（§20 构建资产、§24 已安装应用、§25 我的应用、§30 便携版应用、§34 SHA-256 完整性校验、§35 存量应用管理、§36 自定义扫描路径、§37 Node 全局包、§46 规范应用标识；D1–D5 核心边界）、ADR-0004（流式安装引擎与 SHA-256 校验）、ADR-0010（规范应用标识）、ADR-0022（「我的应用」合并视图）、ADR-0028（存量应用匹配引擎 v2）、ADR-0033（自定义扫描路径与 Node 包管理器生命周期）、`AGENTS.md`（IPC 命名约定与规则）。

---

## 1. 背景与现状问题梳理

当前项目的安装、更新、卸载与下载编排存在两类核心问题：**业务行为缺陷（更新覆盖错位与格式错配）** 与 **代码架构分散（跨目录耦合）**。

### 1.1 现行机制梳理与根因诊断

1. **「更新」忽略已安装位置，强行安装到默认 `yezi-apps` 目录（`jbgit` 典型故障）**：
   - 前端点击「更新」触发 `install_app(appId)`；`src-tauri/src/commands/installer_install.rs` 仅在入口特判 `NodePm::from_method`，对其余所有应用**完全未读取现有 `InstalledApp` 记录**。
   - 便携资产（ZIP / Tarball / PortableBinary）统一调用 `dirs_or_fallback_with_base(id, effective_portable_dir)`，直接解压/复制到 `%LOCALAPPDATA%\Programs\yezi-apps\<owner>-<repo>`（macOS `~/Applications/yezi-apps`，Linux `~/.local/bin/yezi-apps`）。
   - 结果：用户自行配置在 `D:\bin\jbgit.exe`、`D:\PortableApps\jbgit\`、`~/.local/bin/jbgit` 或 `~/Applications/Foo.AppImage` 的应用，更新后会在 `yezi-apps` 生成一份重复副本，用户 `PATH` 或原位置上的旧版本未被替换，且数据库 `install_path` 被改写为 `yezi-apps`，Windows 还会对 CLI 工具误建桌面快捷方式。
2. **更新选包缺乏安装形态亲和（Asset Affinity）**：
   - `commands/installer_download.rs::select_download_asset` 每次都按全局静态权重 `select_best_asset_for_repo` 选包（Windows: `msi > setup_exe > portable_zip > portable_tarball > portable_binary`）。
   - 若用户原本安装的是便携版或裸单文件（无注册表卸载项），而 Release 同时提供 `setup_exe` 与 `portable_zip`，点击更新会错误下载 `setup_exe` 并唤起安装向导安装到 `C:\Program Files`，制造双份安装；反之亦然。
3. **Windows 单文件便携 `.exe` 被误判为外部安装程序（`SetupExe`）**：
   - `release_assets/single.rs` 将**所有 `.exe`** 一律归类为 `AssetKind::SetupExe`。
   - 对于 `jbgit.exe`、`yt-dlp.exe`、`caddy.exe`、`rclone.exe` 等单文件单体应用，YeZi 会直接运行它并当作安装向导等待退出，导致新装与更新均失败或写回空路径。
4. **共享目录与专属目录未区分，存在误删用户数据风险**：
   - 裸 CLI 二进制常平铺在共享目录（如 `D:\bin\`、`~/.local/bin/`）中，若对父目录执行 `atomic_swap_dir` 会清空同目录下所有其他工具。
   - 便携应用专属目录（如 `D:\PortableApps\MyApp\` 或 `yezi-apps\<id>\`）中常存放用户配置与数据（`config.yaml`、`data/`、`settings.json` 等）；现行 `executor_portable.rs::atomic_swap_dir` 直接整目录替换并删除 `.bak`，会清空用户便携配置。
5. **跨平台安装/更新多处缺口**：
   - **Windows**：`.msix` 在 `single.rs` 与 `executor_windows.rs` 间口径不一致（直接 `Command::new("*.msix")` 无法运行）；外部安装器完成后若路径嗅探返回空，会冲掉原有效的 `install_path`；无法识别 Scoop 托管目录（`scoop/apps/*/current`）导致误覆写软链/目录。
   - **macOS**：`executor_macos.rs` 硬编码拷贝至 `/Applications`（未按 ADR-0004 降级至 `~/Applications`，也未原地替换位于 `~/Applications` 或自定义路径的 `.app`）；`.app.zip` / `.app.tar.gz` 不会按 `.app` 包原地替换；未识别 Homebrew Cellar 路径保护。
   - **Linux**：`executor_linux.rs::install_appimage` 直接在 `~/Downloads` 赋权并**阻塞运行 AppImage**，既未搬运至托管目录，也未原地替换旧版 AppImage；`rpm_install_argv` 使用 `pkexec rpm -i`，在已安装旧版升级时必然报错（应为 `rpm -U`）。
6. **核心逻辑分散在多个目录，违背单组件收口原则**：
   - 安装编排在 `commands/installer_install.rs`、下载与选包在 `commands/installer_download.rs`、卸载与便携目录归属校验在 `commands/installer_uninstall.rs`（甚至 `commands/scanner.rs` 反向依赖 `commands/installer_uninstall`）、底层执行分散在 `installer/executor*.rs`、`installer/managed.rs`、`installer/paths.rs`。
   - 后端缺乏按 `app_id` 的并发互斥锁，安装/更新/卸载并发调用可能互相踩踏。

---

## 2. 设计目标与核心原则

1. **单一高内聚组件收口（`src-tauri/src/installer/`）**：
   - 将安装、更新、卸载、选包与下载编排、布局判定与策略规划、原地原子替换、平台适配器、权限/所有权守卫与并发锁**全部收口至 `src-tauri/src/installer/`**。
   - `src-tauri/src/commands/installer_*.rs` 退化为纯薄 IPC 适配器（仅做入参归一化 `require_app_id`、调用 `installer::engine` 与错误映射），与 `CONTEXT.md` §二.2「命令层只做参数校验与返回映射」保持一致。
2. **外部安装程序 vs 单体/便携原地更新的清晰分流**：
   - **外部安装程序**（Windows MSI / Setup EXE / MSIX、macOS PKG、Linux DEB / RPM）：统一调起系统/官方外部安装程序，等待完成、识别取消，并核验更新后路径与静态版本。
   - **单体应用 / 便携应用**（单文件二进制 `jbgit.exe`/`jbgit`、Windows/Unix 便携 ZIP/Tarball、macOS `.app` 包、Linux `.AppImage`）：
     - **更新时**：严格更新到**原本所在位置**（原地原子替换，失败完整回滚），绝不偷偷装到 `yezi-apps`，绝不破坏共享目录同级文件，绝不抹除用户便携配置/数据。
     - **首次安装时**：安装到受管位置（`portable_dir/<owner>-<repo>` 或平台标准应用目录），并记录清晰的所有权边界（`install_scope`）。
   - **包管理器托管应用**：Node 全局包（`npm`/`pnpm`/`yarn`/`bun`）继续由所属包管理器原地升级/卸载（ADR-0033）；外部包管理器（Scoop / Homebrew / Flatpak / Snap / Nix）显式识别并**拒绝盲目覆写其受管目录/软链**，返回精确可复制的原生升级命令。
3. **跨平台一等公民（Windows / macOS / Linux）**：
   - 规划层（`installer/plan.rs`）为**纯跨平台逻辑**，所有 `(OS × ExistingLayout × AssetKind × InstallMode)` 策略矩阵可在任意宿主 OS 上通过单元测试 100% 锁定。
   - 平台执行层收口于 `installer/platform/{windows,macos,linux}.rs`，消除各端特例散落。

---

## 3. ADR 契约兼容性与修订声明

- **D1 / D2 / D4 / D5**：完全兼容。不引入中心化后端；`install_scope` 持久化于本地 SQLite `installed_apps`（`CURRENT_USER_VERSION` 升至 `10`，向后兼容存量行）；前端状态与文案遵循 Linear 去彩单色规范与 `docs/count-display.md`。
- **D3 / ADR-0004（流式 SHA-256 校验与多平台安装引擎）**：
  - SHA-256 强制流式校验与 `unverified-asset-required` 确认门禁保持零妥协。
  - **显式修订 ADR-0004 §3 以下 4 处实现缺陷**（将在 **ADR-0035** 正式记录并标注修订关系）：
    1. **Windows `PortableBinary`**：放开 Windows 平台单文件便携 `.exe` 支持（不再把所有 `.exe` 强制视为 `SetupExe`）。
    2. **Linux `RPM`**：由 `pkexec rpm -i` 修订为 `pkexec rpm -U`（同时支持新装与原地升级，修复 `-i` 升级报错）。
    3. **Linux `AppImage`**：修订为落盘托管安装（复制至受管便携目录并 `chmod 0o755`，不再阻塞运行 `~/Downloads` 下的临时文件）及原地原子替换更新。
    4. **macOS `DMG`**：补齐原 ADR-0004 已声明但未落地的 `/Applications` 无写权限降级至 `~/Applications`，并支持按既有 `.app` 路径原地替换。
- **ADR-0033（外部导入非破坏卸载边界）**：
  - 外部自定义路径导入的应用（`install_scope = external_inplace`）经 YeZi 原地更新后，**保持外部所有权不变**：卸载时绝不自动 `remove_dir_all` 删除外部目录，仍仅调用官方卸载程序或提示「从列表移除」。
- **IPC 命名约定（`AGENTS.md`）**：
  - `install_app` 新增可选参数 `mode: Option<String>`（前端 camelCase `mode`，取值 `"install" | "update"`，缺省自动推断，100% 兼容旧调用）。
  - 响应结构体 `InstalledApp` 新增 `install_scope` 字段（`snake_case`，`#[serde(default)]`）。

---

## 4. 统一组件架构（`src-tauri/src/installer/`）

```text
src-tauri/src/commands/
├── installer_install.rs    (薄壳：require_app_id -> installer::engine::install_or_update)
├── installer_download.rs   (薄壳：download_asset / cancel_download / show_file_in_folder / open_folder)
├── installer_uninstall.rs  (薄壳：uninstall_app / unmanage_app -> installer::engine::uninstall)
└── installer_query.rs      (薄壳：get_installed_apps / launch_app / probe_app_version / set_app_version)
                                          │
                                          ▼
src-tauri/src/installer/   ◄── 唯一高内聚安装/更新/卸载组件
├── mod.rs                 # 公开门面与核心领域枚举（AssetKind, InstallMode, InstallScope, InstallStrategy, ...）
├── engine.rs              # 统一编排器 InstallEngine：
│                          #   - install_or_update(app_handle, state, InstallRequest) -> AppResult<InstalledApp>
│                          #   - uninstall(state, app_id) -> AppResult<bool>
│                          #   - download_only(app_handle, state, app_id, asset_name) -> AppResult<DownloadAssetResult>
│                          #   - InstallLockRegistry（按 canonical app_id 互斥，防止并发安装/更新/卸载踩踏）
│                          #   - 统一 WideEvent 埋点与 yezi://download-progress 状态推送
├── plan.rs                # 纯跨平台规划器（零网络、可注入文件系统快照单测）：
│                          #   - inspect_existing_layout(existing, owned_portable_dirs) -> InstalledLayout
│                          #   - select_asset_for_plan(assets, repo, host, existing_layout, explicit_asset, mode)
│                          #   - classify_downloaded_exe(path, asset, existing_layout) -> ExeDisposition
│                          #   - build_install_plan(...) -> Result<InstallPlan, PlanError>
├── download.rs            # 选包、SHA-256 未校验门禁、镜像回退下载管线（从 commands/installer_download.rs 迁入）
├── downloader_http.rs     # 流式 HTTP 下载 + DownloadRegistry 取消注册表
├── downloader_progress.rs # 分块流式 SHA-256 校验、进度节流发射与 hash-skip
├── inplace.rs             # 跨平台原地原子更新与安全落盘原语：
│                          #   - atomic_swap_file（单文件 / AppImage 原地替换 + .bak 回滚 + Windows 占用重试）
│                          #   - extract_single_binary_for_inplace（从 ZIP/Tarball 精准提取目标二进制替换共享目录单文件）
│                          #   - atomic_swap_yezi_dir（YeZi 便携目录基于 .yezi-manifest.json 保留用户配置/数据）
│                          #   - overlay_external_dedicated_dir（外部专属目录安全覆盖 + .bak 账本回滚，绝不删未知用户文件）
│                          #   - preflight_writable / inspect_symlink_safety / is_protected_or_shared_dir
├── portable.rs            # 安全 ZIP / Tarball 解压（体积与条目配额、防 ZipSlip、统一剥离单层版本顶目录、二进制名清洗）
├── platform/
│   ├── mod.rs             # 平台分发 + InstallOutcome + 增强安装器签名/PE 子系统嗅探
│   ├── windows.rs         # MSI、Setup EXE、MSIX 调起、Windows 快捷方式策略
│   ├── macos.rs           # DMG 挂载/卸载 + 目标感知 .app 原子替换（/Applications <-> ~/Applications / 原地）、PKG
│   └── linux.rs           # AppImage 托管安装与原地替换、DEB (dpkg -i)、RPM (rpm -U)、包路径反查
├── uninstall.rs           # 统一卸载编排与安全清理（合并 commands/installer_uninstall.rs 与 executor_uninstall.rs）
├── node_pm.rs             # Node 全局包管理器生命周期（npm / pnpm / yarn / bun）
├── managed.rs             # InstalledApp 盘点自愈、版本比较、启动路径解析与 update_results 同步
├── version_probe.rs       # 显式手动 `--version` 探测
└── paths.rs               # 跨平台目录解析、环境变量展开、自有目录 containment 校验、注册表卸载器定位
```

---

## 5. 核心领域模型与数据契约

### 5.1 新增领域枚举（`installer/mod.rs` & `models.rs`）

1. **`InstallMode`**（入站操作意图）：
   - `Install`：首次安装或用户在详情页显式指定新安装目标；
   - `Update`：在「我的应用」触发更新（单项或批量），强制优先原地升级并执行格式亲和约束；
   - `Auto`（兼容未传 `mode` 的旧调用）：若数据库已存在该 `app_id` 记录且未指定 `custom_install_dir` / `asset_name`，视为 `Update`；否则视为 `Install`。
2. **`InstallScope`**（持久化到 `installed_apps.install_scope`，区分所有权与清理权限）：
   - `yezi_portable`：YeZi 在 `portable_dir/<owner>-<repo>` 创建并全权托管的便携目录（含 ZIP / Tarball / 单文件二进制 / Linux AppImage）；
   - `external_inplace`：原本位于用户自定义路径的外部单体/便携应用（单文件、`D:\PortableApps\MyApp\`、自定义 `.AppImage`、自定义目录 `.app`），由 YeZi 原地更新，**卸载不自动删除外部目录**；
   - `system_installer`：通过系统/外部安装程序安装（MSI / Setup EXE / MSIX / PKG / DEB / RPM / 系统注册表导入），卸载走官方卸载程序；
   - `macos_app`：YeZi 通过 DMG / `.app.zip` / `.app.tar.gz` 安装到 `/Applications` 或 `~/Applications` 的 `.app` 应用包；
   - `node_pm`：Node 全局包管理器托管（`npm` / `pnpm` / `yarn` / `bun`）。
   - **存量数据兼容推断**：数据库存量行 `install_scope` 默认空串 `""`，运行时由纯函数 `infer_legacy_scope(app, owned_portable_dirs)` 无损推导（Node PM → `node_pm`；便携方式且路径命中 `owned_portable_dirs` → `yezi_portable`；便携方式但在外部 → `external_inplace`；其余 → `system_installer`）。
3. **`InstalledLayout`**（由现有 `InstalledApp` + 磁盘只读探测得出的当前布局）：
   - `None`（未安装，或旧路径已彻底消失且系统嗅探不到）
   - `NodeGlobal { pm, package_name, pkg_dir }`
   - `ExternalPkgManager { manager: ExternalPmKind, package_hint: Option<String>, path }`（识别 Scoop / Homebrew / Flatpak / Snap / Nix）
   - `SystemInstaller { kind_hint, install_path, has_uninstaller }`（Windows 注册表/MSI/Setup、macOS PKG、Linux DEB/RPM）
   - `YeziPortableDir { app_dir, entry_path, kind_hint }`
   - `ExternalSingleBinary { binary_path, parent_is_shared: bool }`（例如 `D:\bin\jbgit.exe`、`~/.local/bin/jbgit`）
   - `ExternalDedicatedDir { app_dir, entry_path }`（例如 `D:\PortableApps\jbgit\`，独占单应用目录）
   - `MacAppBundle { bundle_path, parent_dir, is_yezi_managed: bool }`（例如 `/Applications/Foo.app`、`~/Applications/Foo.app`、`/Users/me/Apps/Foo.app`）
   - `LinuxAppImage { file_path, is_yezi_managed: bool }`（例如 `~/Applications/Obsidian.AppImage`、`yezi-apps/.../Obsidian.AppImage`）

### 5.2 SQLite Schema 迁移（`CURRENT_USER_VERSION = 10`）

- 在 `src-tauri/src/db/schema.rs` 增量迁移至版本 `10`：
  - `ensure_column("installed_apps", "install_scope", "ALTER TABLE installed_apps ADD COLUMN install_scope TEXT NOT NULL DEFAULT ''")`
- `InstalledApp` 新增：
  ```rust
  #[serde(default, skip_serializing_if = "String::is_empty")]
  pub install_scope: String,
  ```
- 前端 `src/types/index.ts` `InstalledApp` 同步增加可选 `install_scope?: InstallScope`。

---

## 6. 规划决策矩阵（`installer/plan.rs`）

### 6.1 现有布局识别规则（`inspect_existing_layout`）

按以下确定性优先级对 `existing: &InstalledApp`（及其 `install_path`）进行只读判定：

1. **Node 全局包**：`NodePm::from_method(&existing.install_method).is_some()` → `NodeGlobal`。
2. **外部包管理器路径/软链保护**：对 `install_path` 及 `read_link` / `canonicalize` 后的真实路径进行路径特征检测：
   - Windows：`*\scoop\apps\<pkg>\*` → `ExternalPkgManager(Scoop)`
   - macOS / Linux：`*/Cellar/<pkg>/*` 或 `*/Caskroom/<pkg>/*` → `ExternalPkgManager(Homebrew)`；`/nix/store/*` → `ExternalPkgManager(Nix)`；`/snap/*` → `ExternalPkgManager(Snap)`；`/var/lib/flatpak/*` 或 `~/.local/share/flatpak/*` → `ExternalPkgManager(Flatpak)`。
   - **安全不变量**：命中任一外部包管理器时，规划器直接返回 `BlockedByExternalPm { manager, suggested_command }`，**绝不覆写其内部文件或破坏软链**。
3. **macOS `.app` 包**：路径本身为 `*.app` 目录或其祖先存在 `*.app` 目录（且未命中 Homebrew Caskroom 以外的外部 PM 禁止区；注：Homebrew Cask 安装在 `/Applications/Foo.app` 时若非软链入 Caskroom，按普通 `.app` 原地替换处理，若为指向 Caskroom 的软链则触发 Homebrew 保护）→ `MacAppBundle`。
4. **Linux `.AppImage`**：文件扩展名为 `.appimage`（大小写不敏感）→ `LinuxAppImage`。
5. **系统安装程序**：
   - `install_method` 为 `msi` / `setup_exe` / `pkg` / `deb` / `rpm`；或
   - `install_method == "system_import"` 且存在有效 `uninstall_command`（或 Windows 卸载注册表命中路径锚定 / Linux `dpkg -S` 或 `rpm -qf` 归属系统包）→ `SystemInstaller`。
6. **YeZi 自有便携目录**：路径严格落在 `owned_portable_dirs` 内（`is_owned_portable_dir`）→ `YeziPortableDir`。
7. **外部便携 / 单体应用（`jbgit` 场景核心）**：
   - 路径为真实文件（或指向用户可写真实文件的软链）且无系统卸载器：
     - 判定父目录 `parent` 是 **共享目录** 还是 **专属单应用目录**：
       - 判定为 **共享目录**（`parent_is_shared = true`）的条件（命中任一即共享）：
         - `parent` 属于系统/公共/根/用户主目录/Desktop/Downloads/Program Files/PATH 通用 bin 目录（如 `bin`、`scripts`、`tools`、`shims`、`~/.local/bin`、`/usr/local/bin`），或 `parent` 在 `custom_scan_dirs` 中本身作为多应用父目录/裸 CLI 目录；
         - `parent` 下存在其他无关可执行文件（非同应用辅助进程）或存在其他应用子目录；
         - `parent` 与该目标二进制名称/应用名/仓库名无明显专属归属且目录内存在多个无关联顶层文件。
       - 若 `parent_is_shared == true` → `ExternalSingleBinary { binary_path, parent_is_shared: true }`。
       - 若 `parent_is_shared == false`：
         - 检查 `parent` 内是否仅含该主程序（及可选少量配置文件/README/LICENSE，无 DLL/共享库/资源子目录），且目录内只有单一可执行文件：
           - 若本次更新资产是单文件二进制 → 走 **单文件原地替换**（最安全，不触碰目录内任何配置文件）；
           - 若本次更新资产是多文件归档（ZIP/Tarball）→ 走 **`ExternalDedicatedDir` 安全覆盖更新**（保留未追踪用户配置/数据）。

### 6.2 Windows `.exe` 双阶段判别（外部安装器 vs 单体二进制）

彻底解决 Windows 上 `jbgit.exe` / `yt-dlp.exe` 与 `Motrix-Setup.exe` 混淆的问题：

1. **阶段 1 — 下载前分类（`release_assets/single.rs` + `context.rs`）**：
   - 显式安装器关键词（`setup`、`installer`、`install`、`.paf.exe`、`bootstrapper`、`websetup`）→ 保持 `AssetKind::SetupExe`。
   - **跨平台同族上下文消歧（Stage 2 `context.rs`）**：若同一 Release 中存在相同 `template_key` 的 Unix `PortableBinary`（如 `jbgit-linux-amd64`、`jbgit-darwin-arm64`），且 Windows `.exe` 不含安装器关键词（如 `jbgit-windows-amd64.exe`）→ 提升为 `AssetKind::PortableBinary`（`os = windows`）。
   - 显式便携关键词（`-portable.exe` / `_portable.exe`）且不含 `setup`/`installer` → `AssetKind::PortableBinary`（`os = windows`）。
   - 其余未标明的桌面 `.exe` 在下载前维持 `SetupExe`，交由阶段 2 落盘后二进制嗅探最终拍板。
2. **阶段 2 — 下载后 PE 二进制与签名嗅探（`installer/platform/mod.rs`）**：
   - 扫描已下载的 `.exe` 头部与 PE 结构（纯字节解析，零进程执行）：
     - 嗅探已知安装器特征：`NullsoftInst`（NSIS）、`Inno Setup`/`InnoSetup`/`jr.Inno`（Inno）、`.wixburn`/`WixBundle`（WiX Burn）、`SquirrelAwareVersion`/`velopack`（Squirrel/Velopack）、`InstallShield`、`;!@Install@!UTF-8!`（7z SFX）、`WinRAR SFX`、PE VersionInfo `FileDescription`/`ProductName` 含 `Setup`/`Installer`。
     - 解析 PE Optional Header `Subsystem` 字段：`IMAGE_SUBSYSTEM_WINDOWS_CUI (3)` 为控制台 CLI 程序，`IMAGE_SUBSYSTEM_WINDOWS_GUI (2)` 为图形程序。
   - **最终裁决规则（`ExeDisposition`）**：
     1. 命中任一安装器签名 或 文件名含安装器关键词 → **`ExternalInstaller`**（调起交互式安装向导）。
     2. 未命中安装器签名，且满足以下任一条件 → **`StandaloneBinary`**（按单文件便携二进制落盘/原地替换，绝不执行！）：
        - 下载前已归类为 `PortableBinary`；
        - PE Subsystem 为 `CUI (3)`（控制台 CLI 工具，如 `jbgit.exe`、`yt-dlp.exe`、`caddy.exe`）；
        - 当前处于 `Update` 模式且现有布局为 `ExternalSingleBinary` / `YeziPortableDir`（无系统卸载器）。
     3. 其余无签名的 GUI `.exe`：若 `mode == Update` 且现有布局是 `ExternalSingleBinary` → `StandaloneBinary`；否则保守按 `ExternalInstaller` 处理（避免误伤自定义 GUI 安装向导）。

### 6.3 更新选包亲和规则（Asset Affinity）

当 `mode == Update`（且未显式指定 `asset_name`）时，`select_asset_for_plan` 按现有布局过滤/加权候选资产（同 OS、兼容架构前提下）：

| 现有布局 (`InstalledLayout`) | 首选资产族（按优先级） | 禁止跨族自动切换（Fail-Closed） |
|---|---|---|
| `SystemInstaller`（Windows） | `msi` ↔ `setup_exe`（原有 `msi` 优先 `msi`，原有 `setup_exe` 优先 `setup_exe`） | 禁止切到 `portable_zip`/`portable_binary` |
| `SystemInstaller`（macOS PKG） | `pkg` > `dmg` | 禁止切到 `portable_binary` |
| `SystemInstaller`（Linux DEB） | `deb` | 禁止切到 `rpm` / `appimage` |
| `SystemInstaller`（Linux RPM） | `rpm` | 禁止切到 `deb` / `appimage` |
| `ExternalSingleBinary`（Windows/macOS/Linux） | `portable_binary`（含 Windows 单体 `.exe`） > 单二进制 `portable_zip` / `portable_tarball` | 禁止切到 `msi` / `setup_exe` / `dmg` / `pkg` / `deb` / `rpm` |
| `ExternalDedicatedDir` / `YeziPortableDir` | 原格式优先：`portable_zip` / `portable_tarball` / `portable_binary` | 禁止切到 `msi` / `setup_exe` / `pkg` / `deb` / `rpm` |
| `MacAppBundle`（macOS） | `dmg` > `.app.zip` / `.app.tar.gz` | 禁止切到 `pkg` / 裸 CLI `portable_binary` |
| `LinuxAppImage`（Linux） | `appimage` | 禁止切到 `deb` / `rpm` |

- **Fail-Closed 契约**：若上游新版本 Release 不再提供与当前布局兼容的资产族（例如以前是便携 ZIP，新版只发 MSI），**绝不静默安装第二份副本到默认路径**，而是返回明确错误：`"最新 Release 未提供与当前安装方式（...）匹配的更新包，可在应用详情页手动选择其他格式安装包"`。

### 6.4 执行策略映射（`InstallStrategy`）

| 场景 | 选定策略 (`InstallStrategy`) | 落盘位置 | 快捷方式 / 元数据行为 |
|---|---|---|---|
| Node 全局包更新 | `NodePmUpgrade` | 包自身全局目录（绑定 prefix/global-dir） | 回读 `package.json` 版本；`install_scope = node_pm` |
| 外部包管理器（Scoop/Brew/Flatpak/Snap/Nix） | `BlockedByExternalPm` | 不落盘 | 拒绝覆写，提示原生升级命令 |
| 外部安装器（MSI / Setup EXE / MSIX / PKG / DEB / RPM） | `ExternalInstaller` | 由外部安装程序控制 | 等待退出 → 嗅探路径（失败保留原有效 `install_path`）→ 校验静态版本防假成功；`install_scope = system_installer` |
| 单体单文件更新（`ExternalSingleBinary` ← 裸二进制） | `InPlaceSingleBinary` | **原文件精确路径**（保持原文件名） | 原子文件替换 + `.bak` 回滚；不建桌面快捷方式；保持 `install_scope = external_inplace` |
| 单体单文件更新（`ExternalSingleBinary` ← 单二进制归档） | `InPlaceSingleBinaryFromArchive` | **原文件精确路径**（仅提取匹配主二进制） | 若归档含多文件运行时依赖（DLL/资源目录），拒绝污染共享目录并报错引导 |
| 外部专属目录更新（`ExternalDedicatedDir` ← 单二进制） | `InPlaceSingleBinary` | **原主程序精确路径** | 仅原子替换主程序，目录内配置/数据零触碰；保持 `install_scope = external_inplace` |
| 外部专属目录更新（`ExternalDedicatedDir` ← 归档） | `OverlayExternalDedicatedDir` | **原专属目录** | 暂存解压（统一剥单层顶目录）→ 账本式覆盖 + `.bak` 回滚；**绝不删除未知用户文件**；保持 `install_scope = external_inplace` |
| YeZi 便携目录新装 / 更新（ZIP / Tarball / 单二进制） | `YeziPortableDir` | `portable_dir/<owner>-<repo>`（更新时沿用原所在 `yezi-apps` 根，即使之后用户改过 `portable_dir` 设置！） | `.yezi-manifest.json` 追踪；更新时迁移未追踪用户文件再原子换入；单文件 CLI 不建桌面快捷方式，GUI 仅新装建快捷方式（更新不复活用户已删快捷方式）；`install_scope = yezi_portable` |
| macOS `.app` 新装 / 更新（DMG / `.app.zip` / `.app.tar.gz`） | `MacAppBundleSwap` | 更新：**原 `.app` 所在目录**；新装：`/Applications` 可写优先，否则降级 `~/Applications` | 同级暂存 + `.bak` 原子替换；回读 `Info.plist` 版本；外部导入 `.app` 保持 `external_inplace`，YeZi 新装记 `macos_app` |
| Linux `.AppImage` 新装 / 更新 | `LinuxAppImagePlace` | 更新：**原 `.AppImage` 精确路径与文件名**（保持 `.desktop` / Dock 不失效）；新装：`portable_dir/<owner>-<repo>/<clean>.AppImage` | 原子替换 + `chmod 0o755`；绝不阻塞拉起；更新保持原 `install_scope`，新装记 `yezi_portable` |

---

## 7. 原地原子更新与安全护栏（`installer/inplace.rs`）

1. **前置安全检查（触盘前 fail-fast）**：
   - 拒绝空路径、控制字符、Windows UNC 网络路径（`is_windows_network_path`）。
   - 拒绝将目录级覆盖/替换目标指向系统受保护目录、盘符根、`/`、`HOME`、`Desktop`、`Downloads`、`Program Files` 或共享 `bin` 目录。
   - 软链检查（`symlink_metadata`）：
     - 若目标文件是符号链接：解析其目标，若指向外部包管理器目录或受保护系统目录则拒绝；若指向用户可写常规文件，则对真实目标执行原子替换并保持符号链接完好（绝不把软链覆盖成普通文件）。
   - 可写性预检：在目标父目录创建并删除探测临时文件（验证写权限与同卷可用性）；无权写入（如 `/usr/local/bin/jbgit` 属 root）时立即报错提示权限不足，不留下半成品。
2. **单文件原子替换（`atomic_swap_file`）**：
   - 将新二进制写入目标同级临时文件 `.<name>.yezi-stage-<pid>-<nonce>` 并 `sync_all()`（Unix 设置 `0o755`，保留原文件权限位中的可执行位）。
   - **Windows**：
     - 备份 `target -> .<name>.yezi-bak-<pid>-<nonce>`（带短暂重试处理杀软/索引器瞬时占用）；
     - 若失败且错误码为 `ERROR_SHARING_VIOLATION (32)` / `ERROR_ACCESS_DENIED (5)`，清理 stage 文件并返回清晰中文提示：`"文件正被占用（可能应用正在运行）：<path>，请关闭应用后重试"`；
     - 切入 `stage -> target`，若失败立即恢复 `bak -> target`；成功后删除 `bak`。
   - **Unix (macOS / Linux)**：
     - 同卷 `rename(stage, target)` 原生原子替换（即使原可执行文件正在运行也不会报 `ETXTBSY`）；若需回滚保护，先保留硬链/备份或依赖 `rename` 原子性，失败清理 `stage`。
3. **YeZi 便携目录用户数据保留（`.yezi-manifest.json`）**：
   - 每次 YeZi 便携安装/更新完成后，在 `app_dir/.yezi-manifest.json` 记录本次解包产生的相对文件列表（`schema: 1`）。
   - 下次更新时：
     - 先将新版本解包到同级 `.stage` 目录；
     - 若旧目录存在 `.yezi-manifest.json`：遍历旧目录中**不在旧清单中**且不与新版本文件冲突的用户文件/子目录（如 `config.yaml`、`data/`、`profiles/`），复制到 `.stage`；
     - 若旧目录无清单（历史版本首次迁移升级）：保守迁移常见用户数据文件/目录（不与新版文件冲突的顶层配置/数据文件及 `data`/`config`/`profiles`/`userdata` 目录）；
     - 执行 `atomic_swap_dir(.stage -> app_dir)`（含 `.bak` 自动回滚），再写入新的 `.yezi-manifest.json`。
4. **外部专属目录安全覆盖（`overlay_external_dedicated_dir`）**：
   - 绝不对外部目录执行整目录删除！
   - 将新版本解包到同级 `.stage` 目录（统一处理 ZIP 与 Tarball 的单层顶目录剥离）。
   - 逐文件检查冲突与写锁：对将被覆盖的既有文件先移至同级 `.yezi-bak-<pid>-<nonce>/` 备份镜像目录，再移入 `.stage` 对应文件；记录新增文件列表。
   - 任一步骤失败（如某 `.dll`/`.exe` 正在运行被锁）：按逆序删除本次新增文件，并将 `.yezi-bak` 中所有备份文件原位恢复，保证外部目录 100% 回到更新前状态！
   - 全部成功后清理 `.yezi-bak` 与 `.stage`；所有未在新归档中出现的既有用户配置/插件/数据文件**原封不动保留**。
5. **外部安装器静默取消/假成功校验**：
   - 若更新前 `existing.version_source == VersionSource::Auto` 且 `existing.version` 非空且能从静态源（注册表 / PE / `Info.plist` / `dpkg` / `rpm`）读到版本：
   - 外部安装器退出码为 0 后，重新读取静态版本 `after_version`；
   - 若 `after_version` 非空、与 `existing.version` 相同（`same_version`），且 `is_version_newer(&after_version, &detail.core.latest_version)` 为真 → 判定外部安装向导未完成实际升级（可能被静默取消），返回明确错误并不覆写数据库版本。
6. **并发互斥锁（`InstallLockRegistry`）**：
   - `AppState` 持有 `install_locks: crate::installer::InstallLockRegistry`（基于规范小写 `app_id` 的 RAII 守卫）。
   - `install_or_update` 与 `uninstall` 入口均须尝试 `try_acquire(&app_id)`；若同一应用已有在途安装/更新/卸载，直接返回错误 `"该应用正在安装或卸载中，请稍候"`，杜绝文件系统与 DB 竞态。

---

## 8. 跨平台详细规格

### 8.1 Windows
- **MSI**：`msiexec.exe /i <path> /qn /norestart`（`MSIFASTINSTALL=7`），非 1602 失败降级交互向导；外部更新完成后保留原有效 `install_path` 并校验注册表版本。
- **Setup EXE**：经 PE 嗅探确认为外部安装程序时，交互式拉起并 `.wait()`，退出码 `1602`/`1`/`2` 映射为用户取消。
- **MSIX / MSIXBundle**：通过 `ShellExecuteExW("open")` 调起系统 App Installer（而非直接 `Command::new`），避免执行失败。
- **单文件便携 `.exe`（`PortableBinary`）**：
  - 首次安装：复制到 `portable_dir/<owner>-<repo>/<clean_name>.exe`（清洗平台/架构/版本后缀并保留 `.exe` 扩展名，如 `jbgit-windows-amd64.exe` → `jbgit.exe`），不创建桌面快捷方式，`install_scope = yezi_portable`。
  - 原地更新：调用 `atomic_swap_file` 直接替换原位置（如 `D:\bin\jbgit.exe`），保持原文件名，不创建桌面快捷方式，保持原 `install_scope`。
- **便携 ZIP / Tarball**：统一剥离唯一顶层包装目录（避免 `app_dir/jbgit-1.2-win64/jbgit.exe` 嵌套）；若更新目标是共享目录单文件，走 `extract_single_binary_for_inplace` 仅替换该单文件。
- **桌面快捷方式策略**：
  - `PortableBinary`（CLI/单体）永不创建桌面快捷方式；
  - `ExternalSingleBinary` / `ExternalDedicatedDir` 原地更新绝不创建额外桌面快捷方式；
  - `YeziPortableDir` 仅首次安装创建桌面快捷方式；更新时仅在原快捷方式已存在且主程序路径变化时刷新，不复活用户已手动删除的快捷方式。

### 8.2 macOS
- **DMG**：`hdiutil attach -nobrowse -readonly`（由 `DmgMountGuard` 保障异常/取消必卸载）→ 定位真实 `.app` 目录（拒绝软链）：
  - 更新既有 `MacAppBundle`：在既有 `.app` 所在目录执行 `stage_and_swap_app_bundle` 原地原子替换；
  - 首次安装：探测 `/Applications` 可写性，可写则装至 `/Applications`，否则自动降级至 `~/Applications`（不存在则创建），原子切入；
  - 完成后读取新 `.app/Contents/Info.plist` 版本并写回真实 `.app` 路径。
- **`.app.zip` / `.app.tar.gz`**：解压至暂存目录后，若顶层包含 `.app` 包且目标是 `MacAppBundle`（或 macOS 首次安装 `.app` 归档），按 `.app` 包原子替换至目标应用目录，而非把 `.app` 埋在 `yezi-apps` 子目录里。
- **PKG**：`open -W <path>` 调起系统安装器；等待完成并嗅探路径/版本，失败保留原有效 `install_path`。
- **单文件便携二进制 / Tarball / ZIP**：新装落 `~/Applications/yezi-apps/<owner>-<repo>/`（或 `portable_dir`）并设 `0o755`；更新既有路径（如 `~/.local/bin/jbgit`）时原子替换原文件。

### 8.3 Linux
- **AppImage**：
  - **首次安装**：复制到 `portable_dir/<owner>-<repo>/<clean_name>.AppImage`（默认 `~/.local/bin/yezi-apps/<owner>-<repo>/`），`chmod 0o755`，记录该路径为 `install_path`（`install_scope = yezi_portable`），**绝不在安装流程中阻塞启动 AppImage**。
  - **原地更新**：将新下载的 AppImage 经 `atomic_swap_file` 原地替换至 `existing.install_path`（保持原文件名与路径不变，确保 `.desktop` `Exec=` 与桌面图标不断链），置 `0o755`。
- **DEB**：`pkexec dpkg -i <path>`（支持新装与升级）+ `dpkg -L` 路径回填 + `dpkg-query` 版本核验。
- **RPM**：修订为 `pkexec rpm -U <path>`（支持新装与原地升级）+ `rpm -ql` 路径回填 + `rpm -q` 版本核验。
- **单文件便携二进制 / Tarball / ZIP**：新装落 `~/.local/bin/yezi-apps/<owner>-<repo>/`（或 `portable_dir`）并按可执行位设 `0o755`/`0o644`；更新既有路径（如 `~/.local/bin/jbgit`）时原子替换原文件。

---

## 9. 前端、IPC 与 Demo 对齐

1. **IPC 契约（`AGENTS.md` camelCase 请求键 / snake_case 响应字段）**：
   - `install_app` 新增可选参数 `mode: Option<String>`（前端键名 `mode?: 'install' | 'update'`）。
   - `useInstallState.ts` 中 `handleInstallApp` 传 `mode: 'install'`，`handleUpdateApp` / `handleBatchUpdateApp` 传 `mode: 'update'`；`useUpdatesState.ts` 回退路径传 `mode: 'update'`。
   - `src/services/api/installer.ts` 同步更新签名，`ipcArgsNaming.test.ts` 与 `cmdAlignment.test.ts` 覆盖验证。
2. **进度与错误反馈**：
   - 后端进入 `installing` 阶段时根据策略发射清晰进度文案（原地更新 / 调起外部安装程序 / 解压至便携目录）。
   - 前端针对文件占用、权限不足、外部包管理器托管、格式不匹配等错误正常透传后端明确文案并在 Toast / 下载任务行可读呈现，不引入冗余弹窗。
3. **Demo 模式（`src/demo/handlers/installer.ts`）**：
   - `handleInstallApp` 接受 `mode` 参数；当 `mode === 'update'` 且应用已存在时，保留既有 `install_path`、`install_method` 与 `install_scope`，仅更新版本与时间戳。

---

## 10. 拆分 Issue 路线图

所有实现拆分为 7 个边界清晰、可独立验证的 Issue（位于 `.scratch/045-unified-installer-update-engine/issues/`）：

1. **`01-installer-domain-model-db-scope-and-exe-classification.md`**：领域枚举、`installed_apps.install_scope` SQLite v10 迁移、Windows 跨平台上下文 `PortableBinary` 分类、增强 PE 安装器签名与 CUI 子系统嗅探。
2. **`02-unified-install-update-planner-and-asset-affinity.md`**：纯跨平台规划器 `installer/plan.rs`（布局识别、共享/专属目录判定、外部包管理器保护、更新资产亲和选包、全平台策略矩阵单元测试）。
3. **`03-atomic-inplace-placement-and-portable-manifest.md`**：原地原子落盘引擎 `installer/inplace.rs` 与 `installer/portable.rs`（单文件原子替换、归档提取单二进制、ZIP 统一剥单层顶目录、`.yezi-manifest.json` 保留用户数据、外部专属目录安全覆盖回滚、权限与软链守卫）。
4. **`04-cross-platform-executors-windows-macos-linux.md`**：跨平台执行层 `installer/platform/{mod,windows,macos,linux}.rs`（Windows MSIX/快捷方式策略、macOS 目标感知 `.app` 替换与 `~/Applications` 降级、Linux AppImage 托管安装与原地更新、`rpm -U` 修复、外部安装器后置版本核验与路径保留）。
5. **`05-unified-installer-engine-and-thin-command-consolidation.md`**：单一组件收口 `installer/engine.rs`、`installer/download.rs`、`installer/uninstall.rs`、`InstallLockRegistry`，将 `commands/installer_*.rs` 瘦身为纯 IPC 包装层，解除 `commands/scanner.rs` 横向耦合，更新 `z_log.rs`。
6. **`06-frontend-update-mode-ipc-feedback-and-demo-parity.md`**：前端 `mode` 参数透传、`InstalledApp.install_scope` 类型对齐、i18n/Demo 同步与前端护栏测试。
7. **`07-end-to-end-regression-suite-adr-0035-and-context-sync.md`**：端到端集成回归测试（覆盖 `jbgit` 单体/便携/外部安装器/macOS `.app`/Linux AppImage/Scoop 守卫/非破坏卸载）、撰写 **ADR-0035** 并同步 `CONTEXT.md`。
