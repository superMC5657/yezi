# ADR-0033: 自定义扫描路径、Node 全局包发现与包管理器纳管生命周期

- **状态**: 已采纳
- **日期**: 2026-12-01
- **关联**: [ADR-0004](0004-streaming-installer-and-checksum-verification.md), [ADR-0010](0010-canonical-app-identifier.md), [ADR-0028](0028-inverted-index-and-boundary-safe-local-app-matching.md)

## 背景

存量应用扫描最初仅覆盖系统注册表（Windows Uninstall / macOS `.app` / Linux `.desktop` + AppImage）、Scoop 与桌面快捷方式。实际使用中存在两类典型遗漏：

1. **内置便携目录与用户自己的软件目录**：通过 YeZi 安装在默认便携目录（`%LOCALAPPDATA%\Programs\yezi-apps\<owner>-<repo>`）下的便携应用在重装系统、清空数据库或导入配置后需要自动重新发现；用户自行解压或存放在其他目录（如 `D:\PortableApps`）中的软件也需要纳入扫描。
2. **Node 全局包**：越来越多开发者 CLI 工具（如 `opencode-ai`、`@openai/codex`）通过 `npm`、`pnpm`、`yarn`、`bun` 全局安装，其包名往往与 GitHub 仓库名不同（如 `opencode-ai` 对应 `anomalyco/opencode`），且后续更新、卸载与终端启动均需由原包管理器托管而非当作桌面安装器处理。

同时需要处理同一软件被多来源重复安装的情况（例如同时通过桌面安装器与 `npm -g` 安装），避免导入列表中出现重复条目或跨候选误匹配。

## 决策

### 1. 自定义扫描路径（`custom_scan_dirs`）

- `custom_scan_dirs`（JSON 字符串数组，默认 `"[]"`）是受管设置项，并在用户配置导出/导入白名单（`IMPORT_SETTINGS_ALLOWLIST`）内。
- 校验与归一化集中在 `scanner::scan_dirs`：拒绝空路径、控制字符、UNC 网络路径、盘符/文件系统根目录、系统关键目录（Windows `%WINDIR%`、`<盘符>:\Windows`、`<盘符>:\ProgramData\Microsoft` 及其子目录；Unix `/`、`/bin`、`/sbin`、`/usr`、`/etc`、`/var`、`/System`、`/Library`）与超过 20 项的列表，并做大小写/分隔符归一化去重。设置保存、配置导入与 `save_custom_scan_dirs` 共用这一入口。
- 前后端通过 `list_custom_scan_dirs` / `save_custom_scan_dirs`（camelCase 参数 `{ dirs, previousDirs }`）管理。Core 在同一事务内将相对编辑前列表的增删应用到最新配置，保留其他入口的改动。条目返回 `{ path, exists }`，不存在的目录扫描时静默跳过。「导入本地应用」弹窗的折叠目录栏与「设置 → 存储与安装」共用同一前端 hook。

### 2. 多源扫描与零子进程 Node 全局包发现

`AppScanner::scan_all_sources` 依次整合系统源、内置便携目录、共享目录、Node 全局包与自定义扫描路径。非 Node 来源之间按 `CoveredPaths` 去重；Node 全局包只在彼此之间按包目录去重，以便与桌面安装并存进入多源归并。

- **内置便携目录（`SourceKind::PortableDir`）**：扫描 `portable_dir` 设置（未设置时为 `default_portable_base_dir()`）的一级子目录；它是独立扫描源，不写入 `custom_scan_dirs`。
- **共享目录（`SourceKind::SharedDir`）**：扫描 `shared_dir` 设置（未设置时为 `~/.local/bin`）里直接放着的程序，同样不写入 `custom_scan_dirs`。
  - 每个程序文件各自生成候选。命令名去掉 `.exe` 后缀，保留 `python3.11`、`python3.12` 等名称中的点和版本。只有一个程序时也不当作单应用目录。
  - 不进入子目录：其中的内容属于别的应用，Linux 的默认便携目录就在 `~/.local/bin` 下。
  - 不收 `.cmd` / `.ps1`：它们只是启动装在别处的程序，按程序更新会覆盖掉启动脚本。
  - 相对路径、网络路径、磁盘根目录与系统关键目录不扫描。
  - 直接放在这里的链接在所有来源之后单独识别（`scanner::linked`），例如 Codex CLI 的 `codex.exe`。
    - 只有最终指向本机程序的链接才算。已失效的、指向网络位置、系统目录或包管理器目录（Scoop、Homebrew、Chocolatey、Nix、Snap、`node_modules`）的跳过。
    - 本体已由其他来源识别时不重复列出；多个链接指向同一本体时只取名字最短的。
    - 安装路径记链接本身：本体的路径常含版本号，自更新后就不存在了。
    - 本体没有版本资源时，版本取路径里离程序最近的版本号，如 `releases/0.180.0-x86_64-pc-windows-msvc`。
  - 共享目录里的普通程序按单个文件纳管。导入时把目录随本机安装记录保存，后来更改共享目录或导入其他机器的设置也不扩大原程序的更新范围。首次更新需要核对并绑定该文件。压缩包的其他内容不会解到这里。
- **自定义扫描路径（`SourceKind::CustomDir`）**：每个目录按以下顺序判定摆放形态，总深度不超过 2 层：
  1. **形态 4 — Node 全局目录**：目录本身名为 `node_modules` 或直接包含 `node_modules/`，按包管理器布局标记（`.pnpm` / 锁文件）、路径特征与 bin 目录中仅出现的某一包管理器 shim 推断所属包管理器，走全局包解析。
  2. **形态 2 — 单应用目录**：目录本身是 `*.app`、根部含 `package.json`、含与目录同名的主程序，或只有唯一可执行文件且无 CLI shim / 子应用 / AppImage。
  3. **形态 1 — 多应用父目录**：逐个探测一级子目录（`*.app`、`package.json`、Linux `.desktop`、主程序）与平铺的 AppImage。
  4. **形态 3 — 裸 CLI 目录**：平铺多个可执行文件或含 `.cmd` / `.ps1` shim 时，每个文件生成独立候选；与形态 1 同处一个父目录时两者结果一并保留。
  
  **扫描、导入与刷新阶段严禁对任何可执行文件执行 `--version` 或其他探测子进程**，版本只取 PE VERSIONINFO、`Info.plist`、`.desktop`、`package.json`、文件名或链接本体的路径；读不到时记为版本未知，唯一的例外是 §4 的用户手动探测版本。
- **零子进程 Node 全局包发现（`SourceKind::Npm` / `Pnpm` / `Yarn` / `Bun`）**：不调用任何包管理器 CLI，只读取环境变量（`npm_config_prefix` / `NPM_CONFIG_PREFIX`、`NVM_HOME` / `NVM_SYMLINK`、`FNM_MULTISHELL_PATH`、`VOLTA_HOME`、`NODIST_PREFIX`、`PNPM_HOME`、`XDG_DATA_HOME`、`YARN_GLOBAL_FOLDER`、`BUN_INSTALL`）、npmrc（只取 `prefix=`，凭据键从不读取）、pnpm rc（只取 `global-dir=` / `pnpm-home=`）、`PATH` 中包管理器所在目录及各平台默认路径；枚举全局 `node_modules` 顶层 `<pkg>` 与 `@scope/<pkg>` 的 `package.json`（不递归包内 `node_modules`，跳过包管理器自身），提取名称、版本、作者、归一化仓库坐标与首选 `bin` 命令。`homepage` 只在指向 GitHub / GitLab / Codeberg 时才作为仓库坐标。

### 3. 高置信信号与多源归并（ADR-0028 扩展）

- `MatchReason::RepositoryCoord`（0.78）要求 `package.json` 仓库坐标匹配收录项的规范 ID 或作者和仓库名。 `MatchReason::PortableDirId`（0.80）依据便携清单中的完整应用 ID 或旧版完整 ID 哈希目录名。二者都达到高置信阈值，且跳过衍生版缺变体词的惩罚。短目录名可能重名，不能独立确认归属。清单明确指定其他应用时排除该候选。
- `CatalogMatchIndex::assign_grouped` 让每个本机条目至多指派给一个收录项，同一收录项的多个来源按 `Registry / MacosApp / Desktop / Appimage > PortableDir / Scoop > Npm / Pnpm / Yarn / Bun > SharedDir / CustomDir > Shortcut`（同级取更高置信度）选出主来源，其余进入 `alternative_sources`。导入前逐个来源校验导入路径，主来源失效时由下一个有效来源顶上。导入弹窗支持行内切换来源，并按所选来源提交 `install_method` / `package_name`。

### 4. 纳管落库与生命周期

- **落库**：Node 全局包记为 `install_method = "npm" | "pnpm" | "yarn" | "bun"`、`install_path` 为包目录、`asset_name` 为校验后的包名、`uninstall_command` 为可复制的包管理器卸载命令。`portable_zip` 只在路径确实位于 YeZi 自有便携隔离目录内时保留，否则降为 `system_import`。
- **由它自己更新的程序**：共享目录里的链接记为 `install_method` 与 `install_scope` 均为 `self_managed`，由 Core 在导入时看磁盘判定，不采信导入请求。
  - 两端提交所选链接的路径和扫描时的目标 `expectedLinkTarget`。导入时重新核对共享目录与链接本体。链接消失、被换成普通文件、改指其他目标或不再合规时，整批导入中止并提示重新扫描。
  - 每次刷新和启动时重新解析链接。刷新时从合规目标同步版本。链接失效、被替换为普通文件或目标不再合规时隐藏该行并拒绝启动，不按名字另找程序。手动设置版本和运行版本探测均不可用。
  - 不参与更新检查，也不显示已缓存的更新。安装、更新与卸载请求一律拒绝，因为写入会改到程序本体，并让它自己的更新程序失效。链接失效时保留管理记录，不能通过同 ID 新装替换它。链接恢复后刷新即可继续使用原关联。
  - 用户只能启动它、隐藏它或取消管理。取消管理只删记录，链接与本体都不动。
- **版本比较**：剥离 `<字母前缀>-v<semver>` 形态的组件 tag 前缀（如 `rust-v0.167.0` → `0.167.0`），复合非 SemVer tag（如 `v26.02-v1.5.7-R2`）保持原有判定。
- **更新检查**：`check_for_updates` 对 Node 全局包优先查询公开 npm registry（读取 npmrc 时仅取无 userinfo 的 `http(s)` `registry=`；scoped 包 `/latest` 返回 404/405 时改读 packument `dist-tags.latest`），失败记一行 `[updater] npm registry fallback` 并回退 GitHub Release。
- **升级与卸载**：包名通过 `validate_npm_package_name` 后，由包目录推导其全局安装位置并绑定到同一份安装（npm `--prefix`、pnpm `--global-dir` / `--global-bin-dir`、yarn `--global-folder`、bun `BUN_INSTALL`），以参数数组调用包管理器（Windows `CREATE_NO_WINDOW`、120s 超时、持续读取输出）。无法识别的布局与 Volta 托管的包拒绝自动执行并给出可复制命令。升级后以包目录内 `package.json` 的真实版本回写记录；卸载后确认包目录已移除才删除纳管记录。两者与资产安装同口径记录 `installer` 起止日志。原有针对 GitHub 二进制资产的 SHA-256 校验边界（ADR-0004）不受影响。
- **`system_import` 卸载**：只运行官方卸载程序；找不到时报错并提示「从列表移除」，**绝不自行删除外部目录**。`portable_zip` / `portable_tarball` / `portable_binary` 卸载维持便携隔离目录清理策略。
- **版本未知与无静态版本源应用的版本探测和手动设置**：注册表 `DisplayVersion`、PE 版本资源等都读不到时，本地版本留空并显示「版本未知」（`version_source = "manual"`），不以收录库的最新版冒充；版本为空的应用不参与更新判定（`is_version_newer` 任一侧为空即返回 `false`），其启动、卸载、锁定、隐藏与取消管理不受影响。`installed_apps.version_source`（`auto | probed | manual`）区分静态权威来源与非静态来源：
  - **手动探测与重探**。除 Node 全局包和自行更新的程序外，用户可在「我的应用」中对单个无静态版本源的应用触发「探测版本 / 重新探测版本」（命令 `probe_app_version`，参数 `{ appId }`）。点击即运行，进行中不可重复触发。
    - **目标**：只运行已纳管记录解析出的主程序（Windows 仅 `.exe`；排除 `.lnk` / `.cmd` / `.ps1`、`.desktop`、`.app` 目录与安装包形态路径，临时下载目录及 `-setup.exe` 等沿用启动路径的安装包守卫）；Node 全局包版本取自 `package.json`，静态自动识别与 YeZi 安装的版本不开放修改或重探。
    - **执行**：参数固定为 `--version`、以参数数组直接运行（不经 shell）、工作目录为主程序所在目录、stdin 置空、Windows `CREATE_NO_WINDOW`；stdout 与 stderr 各只读取前 16 KiB，5 秒未退出即终止进程并取已读到的输出；退出码不参与判定。图形程序忽略 `--version` 时超时且无输出，如实报错而不猜测版本。
    - **解析与写回**：取输出中第一个 `1.2`、`1.2.3`、`1.2.3.4` 或带明确预发布标记（`-beta.1`、`-rc2` 等）的版本号，不从字母数字或点之后截取，构建标记不并入版本，并过滤 URL、端口、OID 与保留/内网 IPv4（如 `192.168.*`、`127.*`、`0.0.0.0`、`169.254.*`、`172.16–31.*`、`224–255.*`）；解析不到即报错、不改记录。成功后写回 `installed_apps.version` 与 `version_source = "probed"` 并按新版本重算更新判定行，前端同步重读更新快照。
  - **手动设置与行内编辑**：仅对同一批无静态版本源的应用开放手动修改（命令 `set_app_version`，参数 `{ appId, version }`）。在「我的应用」点击可编辑版本胶囊或更多菜单「设置/修改版本」可就地展开紧凑输入框（支持 IME 安全回车保存、Esc/失焦取消、留空恢复「版本未知」），写回 `version_source = "manual"` 并重算更新判定行。
  - **刷新不回退与存量归位**：刷新探测到空版本（注册表条目存在但无版本、exe 也无版本资源）时不覆盖已有版本，仅在存量导入记录仍为 `auto` 时自动归位为 `manual` 以便用户修正；刷新读到非空静态版本时仍以其为准并恢复 `version_source = "auto"`。
- **刷新与启动**：刷新时回读包目录 `package.json` 同步外部升级的版本，包已不存在时作幽灵隐藏。启动时在包所属全局目录附近定位 CLI shim 并以绝对路径运行，找不到时交给 PATH 解析命令名；终端工作目录固定为用户主目录（Windows 依次尝试 `wt.exe`、`pwsh` / `powershell`、`cmd start`）。

## 权衡与后果

- **收益**：重装或迁移后可找回便携目录、共享目录、自定义扫描路径与 Node 全局包中的应用；扫描阶段零子进程执行消除了恶意或卡死二进制带来的安全与阻塞风险；多源重复安装归并为单条可切换记录。
- **约束**：手动探测会运行用户纳管的程序本身，因此只由用户对单个应用逐个手动触发，不提供批量入口；不支持 `--version` 或输出误导文本的程序可通过行内手动设置/清空版本兜底，静态自动识别或包管理器托管的版本仍锁定为只读以免与自动同步冲突。不在环境变量、npmrc、`PATH` 或默认路径覆盖范围内的 Node 版本管理器安装不会被自动发现，用户可把其全局目录加入自定义扫描路径（形态 4）。Volta 托管的包与无法识别布局的包需按提示手动升级或卸载。
- **测试保障**：真实 `catalog.json` 评测（原始 `repository` 写法经真实解析器归一化后：未收录包零误匹配、真实包与便携目录高置信召回、双源归并）；四种摆放形态、多源主来源失效顶替、包管理器全局位置绑定、子进程大输出与超时、npmrc 凭据隔离与 `system_import` 非破坏卸载的单元测试；版本输出解析、探测目标校验、输出上限与超时终止、空版本不触发更新与刷新不覆盖已有版本的单元测试；前端 `countDisplay` / `cmdAlignment` / `ipcArgsNaming` 护栏持续验证。
