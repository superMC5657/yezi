# ADR-0033: 自定义扫描目录、Node 全局包发现与包管理器纳管生命周期

- **状态**: 已采纳
- **日期**: 2026-12-01
- **关联**: [ADR-0004](0004-checksum-verification-and-trust-boundaries.md), [ADR-0028](0028-inverted-index-and-boundary-safe-local-app-matching.md)

## 背景

存量应用扫描最初仅覆盖系统注册表（Windows Uninstall / macOS `.app` / Linux `.desktop` + AppImage）、Scoop 与桌面快捷方式。实际使用中存在两类典型遗漏：

1. **内置便携目录与用户自定义软件目录**：通过 Z-Store 安装在默认便携目录（`%LOCALAPPDATA%\Programs\z-store-apps\<owner>-<repo>`）下的便携应用在重装系统、清空数据库或导入配置后需要自动重新发现；用户自行解压或存放在自定义目录（如 `D:\PortableApps`）中的软件也需要纳入扫描。
2. **Node 全局包管理器安装的应用**：越来越多开发者 CLI 工具（如 `opencode-ai`、`@openai/codex`）通过 `npm`、`pnpm`、`yarn`、`bun` 全局安装，其包名往往与 GitHub 仓库名不同（如 `opencode-ai` 对应 `anomalyco/opencode`），且后续更新、卸载与终端启动均需由原包管理器托管而非当作桌面安装器处理。

同时需要处理同一软件被多来源重复安装的情况（例如同时通过桌面安装器与 `npm -g` 安装），避免导入列表中出现重复条目或跨候选误匹配溢出。

## 决策

### 1. 持久化自定义扫描目录（`custom_scan_dirs`）

- 将 `custom_scan_dirs`（JSON 数组字符串，默认 `"[]"`）加入 `settings` 表白名单与用户配置导出/导入白名单（`IMPORT_SETTINGS_ALLOWLIST`）。
- 前后端统一通过 `list_custom_scan_dirs` / `save_custom_scan_dirs`（camelCase 参数 `{ dirs }`）管理，校验拒绝空路径、控制字符、UNC 网络路径、盘符根目录、系统受保护目录与超过 20 项的列表，并做路径规范化与去重。
- 在「导入本地应用」弹窗内提供折叠式目录管理栏，并与「设置 → 存储」双向同步。

### 2. 四源并行扫描与零子进程 Node PM 发现

`AppScanner::scan_all_sources` 在原有系统源与桌面快捷方式基础上并行整合两类新来源：

- **内置便携目录 & 自定义目录（`SourceKind::PortableDir` / `SourceKind::CustomDir`）**：默认扫描 `default_portable_base_dir()` 及其一级子目录；自定义目录支持四类常见布局（Layout 1 便携单应用子目录、Layout 2 解压根单应用、Layout 3 含多独立可执行的扁平目录、Layout 4 含 `package.json` 的 Node 工具目录）。**严禁对未知可执行文件执行 `--version` 或任何探测子进程**，仅通过 PE/文件元数据与清单提取版本和名称。
- **零子进程 Node 全局包发现（`SourceKind::Npm` / `Pnpm` / `Yarn` / `Bun`）**：完全不调用 `npm`/`pnpm`/`yarn`/`bun` 等 CLI 子进程，而是直接读取环境变量（`NPM_CONFIG_PREFIX`、`PNPM_HOME`、`NVM_HOME`/`NVM_SYMLINK`、`FNM_DIR`/`FNM_MULTISHELL_PATH`、`VOLTA_HOME`、`BUN_INSTALL`、`YARN_GLOBAL_FOLDER`）、`.npmrc`（仅解析 `prefix=`，忽略 `_authToken` 等凭据字段）、pnpm rc、`PATH` 相邻全局目录及 OS 默认路径，递归 1~2 级扫描全局 `node_modules`（含 `@scope/pkg`）的 `package.json` 提取名称、版本、归一化仓库坐标、bin 命令与首页坐标。

### 3. 高置信信号与多源归并（ADR-0028 扩展）

- 新增两条高置信匹配依据：`MatchReason::RepositoryCoord`（权重 `0.78`，基于 `package.json` `repository` 或 GitHub/GitLab `homepage` 归一化 `owner/repo` 精确命中收录库 `id`）与 `MatchReason::PortableDirId`（权重 `0.80`，基于便携目录 `<owner>-<repo>` sanitize 名与收录库反向匹配），使包名与仓库名不一致（如 `opencode-ai` → `anomalyco/opencode`）仍可直接高置信命中且对未收录包保持零误匹配。
- `CatalogMatchIndex::assign_grouped` 将同一 `catalog_id` 的多条高/中置信扫描候选按来源优先级（`Registry / MacosApp / Desktop / Appimage > PortableDir / Scoop > Npm / Pnpm / Yarn / Bun > CustomDir > Shortcut`）折叠为一条 `AppMatchResult`，其余来源存入 `alternative_sources`，导入弹窗支持行内切换主来源；导入端不会将全局 Node CLI 错配成桌面 `.exe` 安装路径。

### 4. Node 包管理器全生命周期管理

- **组件 tag 前缀规范化**：版本比较统一剥离常见组件发布前缀（如 `rust-v0.167.0` → `0.167.0`），同时保留复合日期/构件标签（如 `v26.02-v1.5.7-R2`）原有兼容语义。
- **公开 npm Registry 更新检查（fallback 至 GitHub Release）**：`check_app_updates` 对 `npm`/`pnpm`/`yarn`/`bun` 纳管应用优先查询公开 npm registry 元数据（使用共享 HTTP 客户端 `manifest_client()`，读取 `.npmrc` 时仅取公开 registry URL 并严格忽略任何 `_authToken` / `:_auth` / 凭据配置；对 `@scope/pkg` 保留 `@` 并编码 `/` 为 `%2F`，`/latest` 返回 404/405 时降级读取 packument `dist-tags.latest`），未发布或不可达时降级检查 GitHub Release；仅检测模式与普通应用一致。
- **参数数组原地升级/卸载、非破坏性 `system_import` 与终端启动**：
  - 升级与卸载仅在包名通过 `validate_npm_package_name` 严格白名单后，通过固定参数数组（Windows 设 `CREATE_NO_WINDOW`、120s 超时）调用对应包管理器命令（`<pm> install -g <pkg>@latest` / `<pm> uninstall -g <pkg>`），不经过 `cmd /C` 或未校验资产下载门禁；原有针对 GitHub 二进制资产的 SHA-256 校验边界（ADR-0004）保持不变。
  - 外部系统/自定义目录导入（`system_import` / `custom_dir`）卸载仅移除 Z-Store 纳管记录，**绝不递归删除外部用户目录**；`portable_zip` 卸载行为维持便携目录清理策略。
  - 状态刷新回读各自 `node_modules/<pkg>/package.json` 同步外部升级版本或标记幽灵态；启动 CLI 应用时在新终端窗口以用户主目录为工作目录拉起对应命令。

## 权衡与后果

- **收益**：重装或迁移后可无损找回便携目录、自定义目录与全局 Node CLI 工具；扫描阶段零子进程执行消除了恶意或卡死二进制带来的安全与阻塞风险；多源重复安装可优雅归并为单条可切换记录。
- **约束**：未在全局路径环境变量、`.npmrc` 或默认路径覆盖范围内的极偏门 Node 版本管理器安装路径不会在零子进程模式下被发现，用户可通过「自定义扫描目录」（Layout 4 支持直接扫描含 `package.json` 的目录）显式补充。
- **测试保障**：通过真实 `catalog.json` 评估测试（未收录包零误匹配、真实包与便携目录高置信召回、双源归并）、Node PM 参数数组与 `.npmrc` 凭据隔离单元测试、`system_import` 非破坏卸载测试，以及前端 `countDisplay` / `cmdAlignment` / `ipcArgsNaming` 护栏持续验证。
