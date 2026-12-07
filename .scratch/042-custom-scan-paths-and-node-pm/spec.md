# Feature Spec: 自定义本地扫描路径、内置便携目录扫描与 Node 全局包管理器纳管（Custom Scan Paths & Node PM Lifecycle）

> 状态：Ready for Implementation
> 关联契约：`CONTEXT.md`（§24 已安装应用、§25 我的应用、§30 便携版应用、§35 存量应用管理、§44 规范应用标识；D1–D5 核心边界）、ADR-0004（SHA-256 校验边界）、ADR-0010（规范应用标识）、ADR-0022（「我的应用」合并视图）、ADR-0025（动态系统代理）、ADR-0028（存量应用匹配引擎 v2）、`docs/count-display.md`（数量显示规范）、`AGENTS.md`（IPC 命名约定与规则）。

---

## 1. 背景与目标

现行**存量应用管理**（[ADR-0028](../../docs/adr/0028-inverted-index-and-boundary-safe-local-app-matching.md)）在 Windows 仅覆盖卸载注册表、Scoop 与开始菜单 `.lnk`，macOS 仅扫描 `*.app`，Linux 仅扫描 `.desktop` 与默认 `~/Applications` / `~/AppImages`，在以下三类高频场景存在明显缺口：

1. **自定义本地绿色/工具目录不可见**：用户将便携软件或裸 CLI 二进制存放在非系统标准目录（如 `D:\PortableApps`、`D:\Tools\Motrix`、`D:\bin`、`~/.local/bin`）时，现有扫描器无法发现。
2. **ZStore 自建 `portable_dir` 未回扫**：客户端默认将**便携版应用**解压至 `portable_dir`（默认 `%LOCALAPPDATA%\Programs\z-store-apps\<owner>-<repo>`），但清库、换机或重装后，扫描器不会回扫该目录以恢复原便携版管理能力。
3. **Node 全局包管理器 CLI 工具缺失全链路闭环**：通过 `npm` / `pnpm` / `yarn` / `bun` 全局安装的开源工具（如 `opencode-ai` → `anomalyco/opencode`、`@openai/codex` → `openai/codex` 等）无注册表卸载项与桌面 `.lnk`，且在「我的应用」中无法用对应包管理器原地更新/卸载、无法按 `package.json` 同步真实本地版本，也无法直接在终端启动。

本特性将四类本地发现源接入同一套 `AppScanner` 去重与匹配管线，并补齐 Node 全局包管理器来源的完整纳管生命周期。

---

## 2. ADR 契约兼容性声明

- **D1（Strictly FLOSS Catalog）**：严格保持**仅纳管命中精选收录库 + 本地库**的条目。自定义路径与 Node 全局目录扫描出来的未收录程序或普通 npm 依赖包绝不直接进入扫描结果或「已安装应用」表，不绕过 `Canonical App Id`（`owner/repo` / `forge:owner/repo`）。
- **D2（零服务器成本与本地持久化）**：`custom_scan_dirs` 持久化于本地 SQLite `user_settings` 并纳入 `userdata` 导入导出白名单；扫描过程纯本地运行，零网络请求；「我的应用」Node 包管理器本地版本同步仅读取本地 `package.json`。
- **D3 / ADR-0004（SHA-256 校验边界显式说明）**：
  - GitHub Release 安装与更新资产继续强制执行流式 SHA-256 校验及 `unverified-asset-required` 确认门禁，绝不放松。
  - 通过 `npm` / `pnpm` / `yarn` / `bun` 纳管的应用，其升级依赖对应包管理器原生协议与 npm registry 包完整性校验（shasum / SRI），不下载 GitHub Release 资产，因此**不触发** GitHub 无 `checksums.txt` 风险确认弹窗。
- **D4（Linear 去彩单色与 `docs/count-display.md`）**：新增开关、自定义路径管理栏、来源徽标与内联来源切换遵循 Linear 去彩单色体系与 `.status-tag` 样式；禁止在文案中拼接 `({{count}})`。
- **D5（独立连接池与凭据隔离）**：npm registry 更新检查走无认证、系统代理感知连接池（[ADR-0025](../../docs/adr/0025-dynamic-system-proxy-and-asset-cache-convergence.md)），绝不携带 GitHub OAuth Token，且**绝不读取或发送** `.npmrc` 中的 `_authToken` 等私有凭据。
- **IPC 命名规范（`AGENTS.md`）**：前端调用键与命令参数严格使用 `camelCase`（经 `#[tauri::command(rename_all = "camelCase")]` 桥接），响应与请求模型字段严格使用 `snake_case`，视图层禁止直接导入 `api/client`。
- 完成后新增 **ADR-0033** 固化自定义扫描路径与 Node 全局包管理器生命周期契约。

---

## 3. 目标架构与四源发现流水线

```text
[阶段 1：四源并行发现 AppScanner::scan_all_sources(portable_dir, custom_scan_dirs)]
  ├─ 源 A：系统原生源（Windows 注册表/Scoop/.lnk | Linux .desktop/AppImage | macOS .app）
  ├─ 源 B：内置 portable_dir（含默认 %LOCALAPPDATA%\Programs\z-store-apps）
  │        └─ 识别 <owner>-<repo> 子目录直连规范 ID（不混入用户自定义路径列表）
  ├─ 源 C：Node 全局包管理器自动发现（零子进程：npm / pnpm / yarn / bun + nvm/fnm/volta）
  │        └─ 枚举全局 node_modules/<pkg>/package.json 与 <scope>/<pkg>/package.json
  └─ 源 D：用户自定义本地扫描路径（custom_scan_dirs，失效路径静默跳过）
           ├─ 形态 1：多应用父目录（子目录逐一探测）
           ├─ 形态 2：单个应用目录（含主程序或 package.json）
           ├─ 形态 3：裸 CLI 可执行目录（平铺独立二进制 / shim）
           └─ 形态 4：自定义 Node 全局目录（含 node_modules 或本身即 node_modules）
        │  （全程经 CoveredPaths 去重；非 Node 目录绝不执行 --version；深度 <= 2）
        ▼
[阶段 2 & 3：索引召回、强信号打分与多源并存合并]
  ├─ 新增高置信度信号：package.json repository/homepage 仓库坐标 (RepositoryCoord)
  │                    portable_dir <owner>-<repo> 目录命名 (PortableDirId)
  ├─ 同一 catalog_id 命中多个来源时合并为 1 条 AppMatchResult：
  │    默认优先级：原生安装 > PortableDir / Scoop > npm / pnpm / yarn / bun > CustomDir > Shortcut
  │    其余候选置于 alternative_sources: Vec<MatchedSourceCandidate>，供弹窗内联切换
        │
        ▼
[阶段 4：纳管落库与差异化生命周期]
  ├─ PortableDir 扫回 -> install_method = "portable_zip"（完整便携版更新与隔离清理）
  ├─ Node PM 纳管     -> install_method = "npm" | "pnpm" | "yarn" | "bun"
  │                      install_path = 包根目录；asset_name = 真实包名；uninstall_command = 可读提示
  │                      更新检查优先查公开 npm registry（回退 GitHub Release）
  │                      更新/卸载走参数数组调用对应 PM；启动在用户主目录拉起终端执行 CLI
  └─ 外部自定义目录    -> install_method = "system_import"（卸载绝不自动 rm -rf 外部目录）
```

### 3.1 源 B：内置 `portable_dir` 扫描契约（Q7 / Q14）

- 读取当前设置的 `portable_dir`（未配置或为空时回退 `%LOCALAPPDATA%\Programs\z-store-apps` / 平台默认便携根目录，经 `expand_env_path` 展开）。
- **独立管理**：作为内置默认扫描源自动生效，**不写入** `custom_scan_dirs`，避免用户误删；在 `AppImportModal` 仅作只读说明提示。
- **目录匹配**：
  - 扫描其直接一级子目录，复用 `find_exe_in_directory`（及跨平台主程序探测）定位有效主程序；
  - 当子目录名由 `sanitize_dir_name(canonical_id)` 精确反推或匹配某收录项 `<owner>-<repo>`（或完整 slug 匹配）且目录内存在有效主程序时，记录 `source_kind = SourceKind::PortableDir` 与命中提示 `registry_key = Some(canonical_id)`，触发 `MatchReason::PortableDirId` 直达 `high` 置信度（默认勾选）。
  - 通过该来源导入时，`ImportAppRequest.install_method` 为 `"portable_zip"`，使 `install_app` 原地解压升级与 `uninstall_app` 隔离目录清理即时恢复。

### 3.2 源 C：Node 全局包管理器零子进程自动发现（Q2 / Q8）

跨 Windows / macOS / Linux 覆盖 **npm**、**pnpm**、**yarn**（v1 classic global）、**bun**，全程纯文件系统 + 环境变量 + 配置文件解析，**绝不在扫描时调用 `npm root -g` 等外部子进程**：

1. **环境变量与版本管理器探测**：
   - **npm**：`npm_config_prefix`、`NPM_CONFIG_PREFIX`、`NVM_SYMLINK`、`NVM_HOME`（当存在当前链接或版本目录）、`FNM_MULTISHELL_PATH`、`VOLTA_HOME`（`tools/image/packages`）、`NODIST_PREFIX`；
   - **pnpm**：`PNPM_HOME`、`XDG_DATA_HOME/pnpm`；
   - **yarn**：`YARN_GLOBAL_FOLDER`；
   - **bun**：`BUN_INSTALL`；
   - **配置文件解析**：读取 `~/.npmrc`（及 `%APPDATA%\npm\etc\npmrc` / `$PREFIX/etc/npmrc`）中的 `prefix=`；读取 pnpm 全局配置（`%LOCALAPPDATA%\pnpm\config\rc` / `~/.config/pnpm/rc` / `~/Library/Preferences/pnpm/rc`）中的 `global-dir=` / `pnpm-home=`；
   - **`PATH` 推导与 OS 默认路径**：扫描 `PATH` 中 `node` / `npm` / `pnpm` / `yarn` / `bun` 所在目录及其父级（`<dir>/node_modules` 或 `<parent>/lib/node_modules`），叠加各平台默认路径：
     - Windows：`%APPDATA%\npm\node_modules`、`%LOCALAPPDATA%\pnpm\global\*\node_modules`、`%LOCALAPPDATA%\Yarn\Data\global\node_modules`、`%USERPROFILE%\.bun\install\global\node_modules`；
     - macOS / Linux：`/usr/local/lib/node_modules`、`/opt/homebrew/lib/node_modules`、`~/.npm-global/lib/node_modules`、`~/.local/share/pnpm/global/*/node_modules`、`~/.config/yarn/global/node_modules`、`~/.bun/install/global/node_modules`（及 macOS `~/Library/pnpm/global/*/node_modules`）。
2. **`node_modules` 包解析规则**：
   - 枚举顶层 `<pkg>/package.json` 与 `@scope/<pkg>/package.json`（仅 1–2 层，绝不递归包内部嵌套 `node_modules`）；
   - 优先提取具有可执行入口（`bin` 非空，包括字符串或映射）或显式带 `repository`/`homepage` 的包；忽略自身包管理器与纯粹工具库无 `bin` 噪声；
   - 从 `package.json` 提取：`name`（完整包名，如 `@openai/codex`、`opencode-ai`）、`version`、`author`/`publisher`、`repository`（支持字符串简写 `owner/repo`、`github:owner/repo`、`git+https://github.com/owner/repo.git` 及对象 `{ url }`，归一化为仓库坐标）、`homepage`、`bin` 主命令名。
   - **跨平台 shim/二进制关联**：在对应的 bin 根目录验证命令文件是否存在（Windows `<cmd>.cmd` / `<cmd>.ps1` / `<cmd>.exe`；Unix `<cmd>` 可执行/软链），并将 `install_location` 设为包根目录（含 `package.json` 的目录），`package_name` 设为 `name`，`cli_command` 设为首选 `bin` 命令名，`source_kind` 设为 `Npm | Pnpm | Yarn | Bun`。

### 3.3 源 D：用户自定义扫描路径与 4 种摆放形态识别（Q6 / Q13 / Q18）

用户通过 `custom_scan_dirs` 配置的每个目录（校验后归一化，不存在时静默跳过），按以下优先级自动判定与扫描（总深度不超过 2 层，跳过系统目录、`.git`、缓存目录与非全局嵌套 `node_modules`）：

1. **形态 4 —— 自定义 Node 全局目录**：
   - 若目录本身名为 `node_modules`，或直接包含 `node_modules/`（如 `D:\nodejs\node_global\`）：按路径特征与同级 shim 推断包管理器类型（含 `pnpm` / `yarn` / `bun` 特征时归为对应 PM，否则归为 `SourceKind::Npm`），走 `node_modules` 解析器。
2. **形态 2 —— 单个应用目录**：
   - 若目录根直接包含 `package.json`（且非 `node_modules`），按单包读取（归属 `SourceKind::CustomDir`）；
   - 或在 macOS 自身为 `*.app` / 直接包含有效主程序（`.exe` / 唯一或与目录名匹配的二进制），则作为单个应用候选提取（Windows 读 PE `VERSIONINFO` 作为版本）。
3. **形态 1 —— 多应用父目录**：
   - 遍历一级子目录（排除隐藏目录与缓存目录），对每个子目录探测 macOS `*.app`、Linux `.desktop`/`*.AppImage` 或 `find_exe_in_directory` 主程序；不跨入第 3 层。
4. **形态 3 —— 裸 CLI 可执行目录**：
   - 若目录根直接平铺多个独立可执行文件（Windows `.exe` 或 `.cmd`/`.ps1` CLI shim，跳过辅助进程；macOS/Linux 带可执行权限的普通文件或非系统软链，跳过 `.dll`/`.so`/`.dylib`/`.txt` 等非执行文件），为每个有效文件生成独立 `ScannedRawApp` 候选（Windows `.exe` 读 PE 版本，其余不执行 `--version`）。

**硬安全护栏（Q13）**：
- 扫描非 Node 包目录时**绝不启动子进程运行 `--version`**，仅读文件名、目录名、PE 元数据、`.app/Info.plist`、`.desktop` 或 `package.json`。
- Windows 注册表/Scoop/`portable_dir` 与自定义路径之间通过 `CoveredPaths` 去重，但 Node 包管理器与原生安装即使同时命中同一应用，**允许分别保留为独立候选参与多源合并**，避免桌面版静默掩盖用户想切换纳管的 npm CLI 版。

---

## 4. 匹配引擎扩展与多源并存合并（Q3 / Q9 / Q15）

### 4.1 `MatchReason` 与 `AppMatchResult` 扩展

- `MatchReason` 新增：
  - `RepositoryCoord`（`repository_coord`）：`package.json` 中的 `repository` / `homepage` 归一化后与收录项规范坐标（或 `owner/repo`）精确一致；
  - `PortableDirId`（`portable_dir_id`）：`portable_dir` 下子目录名命中 `<owner>-<repo>` 规范标识。
- 置信度分级规则：
  - `RepositoryCoord` 命中：基础分 `+0.78`（直达 `high` ≥ 0.70，默认勾选），且不受 `repo` 派生弱分与衍生版误伤限制（因已通过仓库 URL 精确指认上游坐标）。
  - `PortableDirId` 命中：基础分 `+0.80`（直达 `high` ≥ 0.70，默认勾选）。
  - Node 包（无 `repository` 字段）及自定义普通目录/裸二进制：沿用 ADR-0028 倒排索引与边界安全打分（结合包名、`bin` 命令词干、作者/发布者与版本号），短名/弱名保持 `medium` / `low`（默认不勾选）。
- 倒排索引补充：为支持 `opencode-ai` / `@openai/codex` 等仅在 `package.json` `repository` 中暴露仓库坐标的包，当 `ScannedRawApp.repository_url` 存在并解析出 `owner/repo` 时，直接在索引的 `canonical_id -> entry_idx` 映射表精确召回候选。

### 4.2 多源并存与内联切换结构（Q9）

当同一 `catalog_id` 在本轮扫描中被多个未纳管候选命中时：

1. 在 `matcher.rs` 中，每个「发现来源实体的匹配对」按 `(catalog_id, source_signature)` 保留候选，而非在指派前丢弃次优来源；同一 `scanned` 实体仍只能指派给至多一个 `catalog_id`（保持一对一不串包）。
2. 将命中同一 `catalog_id` 的所有合格匹配归并为 1 条 `AppMatchResult`，按固定优先级选出默认主项：
   `Registry > MacosApp / Desktop / Appimage > PortableDir / Scoop > Npm / Pnpm / Yarn / Bun > CustomDir > Shortcut`（同优先级取 `confidence` 更高者）。
3. 其余候选写入 `AppMatchResult.alternative_sources: Vec<MatchedSourceCandidate>`，字段全部 `snake_case`：
   ```rust
   pub struct MatchedSourceCandidate {
       pub scanned: ScannedRawApp,
       pub local_version: String,
       pub confidence: f32,
       pub confidence_tier: ConfidenceTier,
       pub resolved_executable_path: Option<String>,
       pub match_reasons: Vec<MatchReason>,
   }
   ```
4. 用户在 `AppImportModal` 切换某一行选中的来源时，提交 `ImportAppRequest` 携带用户所选来源对应的 `install_method`、`package_name`、`version`、`install_path`、`uninstall_command` 与 `installed_at`。

---

## 5. 纳管后完整生命周期契约（Q4 / Q10 / Q11 / Q12 / Q13 / Q14 / Q16 / Q17）

### 5.1 持久化模型（免数据库表迁移）

复用现有 `installed_apps` 表结构（`src-tauri/src/db/schema.rs`）：

| 来源类型 | `install_method` | `install_path` | `asset_name` | `uninstall_command` |
|---|---|---|---|---|
| `PortableDir` 扫回 | `"portable_zip"` | 主程序或隔离目录路径 | `"portable_detected"` | `None` |
| `Npm`/`Pnpm`/`Yarn`/`Bun` | `"npm"` / `"pnpm"` / `"yarn"` / `"bun"` | 包根目录（含 `package.json`） | 真实 npm 包名（如 `@openai/codex`） | 规范可读卸载命令（如 `npm uninstall -g @openai/codex`） |
| `CustomDir` 外部目录 | `"system_import"` | 主程序或外部目录路径 | `"system_detected"` | 若有官方卸载器则填，否则 `None` |

### 5.2 检查更新与 SemVer 兼容（Q10 / Q16）

1. **版本对比增强（`installer/managed.rs::is_version_newer`）**：
   - 在剥离前导 `v` / `V` 前，安全剥离常见的仓库组件 tag 前缀（如 `rust-v0.167.0` → `0.167.0`、`cli-v1.2.3` → `1.2.3`，即形如 `<ascii-prefix>-v<semver>` 且前缀不含数字的格式），同时不破坏既有复合非 SemVer tag 规则（如 `v26.02-v1.5.7-R2` 仍保持非 SemVer 返回 `false`）。
2. **Node PM 更新检查分流（`commands/updates_check.rs`）**：
   - 当已安装应用的 `install_method` 为 `npm` / `pnpm` / `yarn` / `bun` 且 `asset_name` 为合法 npm 包名时：
     - **主数据源**：查询对应包管理器公开 registry（先解析 `.npmrc` 中的公开 `http(s)` `registry=`，默认 `https://registry.npmjs.org`；**绝不读取/透传 `_authToken` / `//host/:_authToken` / 凭据**），请求 `<registry>/<encoded-pkg>/latest` 解析 `version`；
     - **回退机制**：若遇到 401/403（私有源）、404 或网络错误，静默回退 `detail_service::resolve_latest_release_lightweight` 查询 GitHub Release；
     - **更新日志**：若存在新版本，异步最佳努力尝试拉取一次对应 GitHub Release 正文（带 `force_refresh` 透传），拉不到时留空 `""`，绝不阻塞或报更新检查失败。

### 5.3 原地升级、一键全部更新与卸载（Q4 / Q11 / Q13 / Q16）

1. **包名安全校验与参数数组调用（`installer/node_pm.rs`）**：
   - 对 `package_name` 执行严格 npm 命名规范校验（仅允许可选 `@scope/` + `name`，字符集 `[a-z0-9._-]`、长度 `1..=214`、禁止首字符 `.` / `_`、禁止空白/控制字符/shell 元字符及 URL/Git 协议）；
   - 查找宿主机对应包管理器可执行文件（Windows 上需显式定位 `.cmd` / `.exe`，`Command::new(...)` 配合 `CREATE_NO_WINDOW` 标志避免黑框闪烁），通过**参数数组**调用：
     - 升级：`npm install -g <pkg>@latest` / `pnpm add -g <pkg>@latest` / `yarn global add <pkg>@latest` / `bun add -g <pkg>@latest`；
     - 卸载：`npm uninstall -g <pkg>` / `pnpm remove -g <pkg>` / `yarn global remove <pkg>` / `bun remove -g <pkg>`；
   - 设置子进程执行超时（默认 120s），失败时截取 stderr 关键尾部并附带「可复制命令」提示。
2. **升级分流与跳过 GitHub 无校验门禁（`commands/installer_install.rs`）**：
   - 在 `install_app` 入口检查既有 `InstalledApp` 记录：当 `asset_name.is_none()` 且当前 `install_method` 为 Node PM 时，直接分流至 `installer::node_pm::upgrade_package(...)`（不下载 GitHub 资产、**不触发** `unverified-asset-required`），升级后重读 `<install_path>/package.json` 的真实 `version` 与路径回写 DB 并清空过期 `update_results` 行。
   - **「一键全部更新」**自动复用 `install_app`，从而零改造前端即支持批量更新。
3. **卸载与外部目录防误删（`commands/installer_uninstall.rs`）**：
   - 当 `install_method` 为 `npm` / `pnpm` / `yarn` / `bun` 时，执行对应包管理器全局卸载命令；成功后移除 DB 纳管记录。
   - 当 `install_method == "system_import"`（含外部自定义目录导入）时，保持仅查找官方卸载程序；**严禁**调用 `remove_dir_all` 删除外部用户目录；无官方卸载器时继续提示用户使用「从列表移除」（`unmanage_app`）。

### 5.4 本地版本自动同步与终端启动（Q11 / Q12 / Q17）

1. **刷新版本同步（`installer/managed.rs::refresh_installed_apps`）**：
   - 对 Node PM 纳管条目，每次加载「我的应用」时检查 `<install_path>/package.json`：
     - 若文件不存在（已被用户在终端卸载），纳入 `ghost_app_ids` 隐藏；
     - 若存在且 `version` 与 DB 记录不一致，自动更新 `app.version` 并将 `(app_id, new_version)` 写入 `corrected_versions` 重算 `update_results` 判定行；
     - 同步修正目录修改时间作为 `installed_at`。
2. **CLI 终端启动（`installer/managed.rs::launch_installed_app` + `installer/node_pm.rs`）**：
   - 当 `install_method` 为 `npm` / `pnpm` / `yarn` / `bun`（或 `install_path` 为 `.cmd`/`.ps1` CLI shim）时：
     - 从 `<install_path>/package.json` 解析首选 `bin` 命令名（校验合法命令名），确认命令或 bin 脚本存在；
     - 工作目录固定使用 **`crate::installer::paths::user_home_dir()`**（`%USERPROFILE%` / `$HOME`），**绝不**落在 `node_modules` 内部；
     - 拉起系统默认终端运行并保持可交互会话：
       - **Windows**：优先尝试 `wt.exe -d <home> cmd /k <cmd>`（若 `wt` 在 `PATH` 中），否则回退 `pwsh.exe`/`powershell.exe` 或 `cmd.exe /c start "" /D <home> cmd /k <cmd>`；
       - **macOS**：`osascript` 唤起 `Terminal.app` 执行 `cd <quoted_home> && <cmd>`；
       - **Linux**：按顺序探测 `x-terminal-emulator`、`gnome-terminal`、`konsole`、`xfce4-terminal`、`alacritty`、`kitty`、`wezterm`、`xterm`，指定工作目录 `<home>` 启动 `<cmd>`。
     - 卡片更多操作中继续保留原有的「打开所在目录」（`show_file_in_folder` / `open_folder`）。

---

## 6. 自定义路径校验、持久化与双入口 UI（Q5 / Q18）

### 6.1 持久化与校验规则

- 设置键：`custom_scan_dirs`，存储格式为规范化 JSON 字符串数组（默认 `"[]"`），注册于 `commands/settings.rs::MANAGED_SETTING_DEFS` 与 `userdata/mod.rs::IMPORT_SETTINGS_ALLOWLIST`。
- 校验函数 `validate_and_normalize_custom_scan_dirs(dirs: &[String]) -> Result<Vec<String>, String>`：
  1. 单条拒绝控制字符、空串、UNC 网络路径（`\\server\share` 或 `//server/share`）；
  2. 展开环境变量后校验：拒绝盘符根目录（如 `C:\`、`D:`、`/`）及系统关键目录（Windows：`%WINDIR%`、`C:\Windows` 及其子目录、`C:\ProgramData\Microsoft`；Unix：`/`、`/bin`、`/sbin`、`/usr`、`/etc`、`/var`、`/System`、`/Library`）；
  3. 大小写/分隔符归一化去重；
  4. 数量上限 **20 条**，超出返回明确错误。
- 返回前端结构 `CustomScanDirEntry`：`{ path: string, exists: boolean }`，失效目录（`exists: false`）扫描时静默跳过，UI 标示「路径不存在」提示用户移除。

### 6.2 双入口交互与标签体系

1. **`AppImportModal.tsx`**：
   - 顶部紧凑可展开「扫描范围与自定义路径」面板：展示内置默认源摘要（系统安装 / 便携目录 / Node 全局工具），支持点击「添加目录」（调 `tauriApi.selectFolder`）或移除路径，变更后保存并立即触发重扫；失效路径显示单色警告标识。
   - 扫描结果行：展示精简来源标签（如 `npm` / `pnpm` / `便携目录` / `自定义目录`）与新匹配依据标签（`仓库坐标一致`、`便携目录标识`）；当 `item.alternative_sources` 非空时，提供紧凑的来源切换选择器（下拉或分段芯片），切换后即时更新该行展示的本地版本、路径与置信度。
2. **`StorageSection.tsx`（设置 → 存储与安装）**：
   - 新增「自定义扫描路径」管理区块（添加 / 删除 / 路径不存在状态提示），与 `AppImportModal` 共用后端 `list_custom_scan_dirs` / `save_custom_scan_dirs`。
3. **`DataBackupRow.tsx` & `manageModel.ts`**：
   - `buildBackupSettings` 透传 `custom_scan_dirs`；`INSTALL_METHOD_LABELS` 增加 `npm: 'npm'`、`pnpm: 'pnpm'`、`yarn: 'Yarn'`、`bun: 'Bun'`。
4. **D4 & `countDisplay.test.ts` 合规**：全组件无自造括号计数文案，遵守单色与现有 `.status-tag` / `.btn-fluent` 规范。

---

## 7. IPC 契约清单（遵守 `AGENTS.md`）

| 命令名 | 请求参数（前端 `camelCase`） | 返回载荷（字段 `snake_case`） | 说明 |
|---|---|---|---|
| `list_custom_scan_dirs` | 无 | `CustomScanDirEntry[]` (`{ path, exists }`) | 读取并探测已保存自定义路径存在性 |
| `save_custom_scan_dirs` | `{ dirs: string[] }` | `CustomScanDirEntry[]` | 校验、去重、落盘并返回归一化结果 |
| `scan_and_match_local_apps` | 无 | `AppMatchResult[]` | 读取 DB 中 `portable_dir` 与 `custom_scan_dirs`，执行四源扫描 |
| `import_matched_apps` | `{ apps: ImportAppRequest[] }` | `number` | 新增可选 `install_method`、`package_name` 字段 |

`ScannedRawApp` 新增可选字段：`repository_url?: string`、`package_name?: string`、`cli_command?: string`。
`AppMatchResult` 新增可选字段：`alternative_sources?: MatchedSourceCandidate[]`（`#[serde(default, skip_serializing_if = "Vec::is_empty")]`）。
`SourceKind` 新增：`portable_dir`、`custom_dir`、`npm`、`pnpm`、`yarn`、`bun`。
`MatchReason` 新增：`repository_coord`、`portable_dir_id`。

---

## 8. 实施 Issue 拆分与依赖拓扑

```text
[01 custom_scan_dirs 持久化/校验 + portable_dir 与通用自定义目录扫描]
   │
   ├──────────────────────────────────────────┐
   ▼                                          ▼
[02 Node PM 零子进程自动发现 & package.json 解析]    │
   │                                          │
   ▼                                          │
[03 仓库坐标/便携ID打分、多源合并与导入落库] ◄──────┘
   │
   ▼
[04 Node PM 更新检查/升级/卸载/版本同步/终端启动 + 外部目录安全护栏]
   │
   ▼
[05 前端双入口路径管理、多源切换、角标、Demo 与 i18n]
   │
   ▼
[06 真实清单评测用例、ADR-0033、CONTEXT.md 同步与全量回归门禁]
```

1. [`01-custom-scan-paths-setting-validation-and-portable-dir-discovery.md`](./issues/01-custom-scan-paths-setting-validation-and-portable-dir-discovery.md)（`ready-for-agent`，`Blocked by: none`）
2. [`02-node-pm-auto-discovery-and-custom-dir-scanner.md`](./issues/02-node-pm-auto-discovery-and-custom-dir-scanner.md)（`ready-for-agent`，`Blocked by: 01`）
3. [`03-repository-coord-matching-and-multi-source-candidates.md`](./issues/03-repository-coord-matching-and-multi-source-candidates.md)（`ready-for-agent`，`Blocked by: 01, 02`）
4. [`04-node-pm-lifecycle-update-check-upgrade-uninstall-launch.md`](./issues/04-node-pm-lifecycle-update-check-upgrade-uninstall-launch.md)（`ready-for-agent`，`Blocked by: 02, 03`）
5. [`05-frontend-custom-paths-source-switcher-and-demo.md`](./issues/05-frontend-custom-paths-source-switcher-and-demo.md)（`ready-for-agent`，`Blocked by: 01, 03, 04`）
6. [`06-eval-tests-adr-0033-and-regression-gates.md`](./issues/06-eval-tests-adr-0033-and-regression-gates.md)（`ready-for-agent`，`Blocked by: 01, 02, 03, 04, 05`）

---

## 9. 整体验收标准

1. **四源发现覆盖**：
   - `%LOCALAPPDATA%\Programs\z-store-apps\<owner>-<repo>` 下的既有便携版可被自动扫回，默认高置信度勾选，导入后恢复 `portable_zip` 更新与安全清理能力；
   - 通过 `npm` / `pnpm` / `yarn` / `bun`（含 nvm/fnm/volta/自定义 prefix）全局安装的 `opencode-ai`、`@openai/codex` 等能零子进程被发现并精确匹配至 `anomalyco/opencode`、`openai/codex`（默认高置信度勾选）；
   - 自定义目录内 4 种摆放形态（多应用父目录、单应用目录、裸 CLI bin 目录、自定义 Node 全局目录）均可正确识别，不执行未知二进制 `--version`，失效目录静默跳过，系统盘根与系统目录被拒绝。
2. **多源并存与无误报**：
   - 桌面版与 npm 版 OpenCode 并存时，扫描结果合并为单行并默认选中优先级更高者，弹窗内可一键切换目标来源；
   - 未收录的普通全局 npm 包（如 `typescript`、`eslint`、`prettier`）在真实 `catalog.json` 上保持零误报。
3. **Node PM 完整生命周期**：
   - 「我的应用」显示 `npm`/`pnpm`/`yarn`/`bun` 技术角标；刷新时自动重读 `package.json` 同步本地版本（外部卸载后隐藏）；
   - 更新检查优先查公开 npm registry（遵循 `.npmrc` 公开 `registry=`，绝不读取 `_authToken`），失败回退 GitHub Release；`is_version_newer` 兼容 `rust-v0.167.0`；
   - 单条更新与「一键全部更新」均通过参数数组调用对应包管理器原地升级（不弹 GitHub 无校验确认框）；卸载仅通过包管理器卸载，外部自定义目录 `system_import` 绝不误删磁盘目录；
   - 点击「启动」直接在用户主目录工作目录拉起终端运行该 CLI 命令。
4. **全量质量门禁**：
   - `cargo clippy --manifest-path src-tauri/Cargo.toml --lib --tests -- -D warnings`
   - `cargo test --manifest-path src-tauri/Cargo.toml`
   - `npx tsc --noEmit`
   - `npx vitest run`（含 `countDisplay.test.ts`、`noDirectInvoke.test.ts`、`ipcArgsNaming.test.ts`、`cmdAlignment.test.ts`）
   - `npx vite build --config vite.demo.config.ts`
   全部零警告、零错误通过。
