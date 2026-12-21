# 050 · 安装、更新与卸载门禁务实化与易用性重构（Installer Usability & Gate Simplification）

> 状态：工单 01–08 已实现并提交；09 的自动化门禁已通过，真机冒烟（W1–W5、M1、L1）待维护者执行，见 [verification.md](verification.md)
> 适用范围：共享核心（`yezi-assets` / `yezi-desktop/src/installer/` / `yezi-core`）与双壳（`apps/tauri` + `apps/gpui`）
> 前置上下文：045（统一安装更新引擎）、047（卸载安全加固）、048（安装生命周期可靠性，已压缩为 `61a54c70`）、049（核心与双壳优化）

---

## 1. 背景与核心问题

047 与 048 以“高安全级系统包管理器”的假设重构了安装、更新与卸载链路：对每一步引入了强密码学/内核句柄举证、字符串级精确身份核对和默认 fail-closed 拦截。但 YeZi 面向的是 **GitHub / 多托管源的开源软件生态**（安装包命名随版本漂移、PE/Info.plist 元数据不全、软件内置自更新、便携目录写自身配置、OneDrive 同步目录、浏览器下载附带 `Zone.Identifier` ADS、系统级 MSI 需要 UAC 弹窗）。

两者假设正面冲突，且 048 未经目标桌面原生实机验收（`verification.md` 原生签收为 `0/4`），导致日常使用出现严重退化：

1. **明明有匹配的构建产物却报“无匹配资产”**（典型复现：已通过扫描纳管的 `T3-Code-0.1.17-x64.exe`，详情页下方明确显示 `windows (x86_64) · setup_exe · 417.8 MB`，顶栏点击更新却红字报错 `该 Release 未提供匹配当前操作系统的安装包资产`）：
   - 根因在 `download.rs::select_download_asset_with_plan` 用 `same_build_line(&p.asset_name, &a.name)` 做**硬过滤**；存量扫描导入记录的 `asset_name = "system_detected"` 永远无法匹配真实文件名，上游改名也会把 `eligible` 过滤成空集，下游 `plan.rs` 再把空集误报为“未提供匹配当前操作系统的安装包资产”。
2. **外部安装器（Setup EXE / MSI / MSIX）装完卡死在“待核对”或直接失败**：
   - `external_identity.rs` + `external_check.rs` 要求安装包 `ProductName`/`CompanyName` 与注册表 `DisplayName`/`Publisher`、安装后主程序 `ProductName`/`CompanyName`/`InternalName` 及 Release 版本号全量精确一致；任一项缺失或写法不同即判 `InstallNeedsVerification`，且未决收据会在 `Receipt::prepare` 锁死后续重试。
   - `platform/windows.rs::install_msi` 删除了静默 `/qn` 失败后的交互向导回退，系统级 MSI 遇 UAC 直接报退出码 `1603`/`1625` 失败。
   - `platform/windows.rs` 删除了 MSIX 的 `ShellExecuteExW("open")` 系统安装器回退，`appx_native` 要求非提权标准用户 + 单入口 + 签名，条件稍不满足即降级为仅下载。
3. **便携包与文件系统洁癖检查大面积误杀正常软件**：
   - `leftovers/files.rs` 拒绝任何 NTFS 附加数据流（包括浏览器/系统自动写入的 `Zone.Identifier`）、拒绝祖先目录含重解析点（OneDrive 桌面/文档、目录联接）、拒绝非固定盘、硬限 256 MB（大量 Electron/桌面应用如 417.8 MB 的 `T3-Code` 直接超限），且运行安装器期间独占钉死父目录句柄。
   - `windows_libraries.rs` 仅靠 45 个硬编码系统 DLL 白名单递归解析 PE 导入表，误杀 32 位程序（查 `System32` 得到 64 位 DLL 报架构不匹配）、误杀 >64MB/总计 >256MB 的 Electron/Qt/CEF 便携包、漏检子目录 DLL。
4. **软件自更新或写配置后，既无法升级也无法卸载**：
   - `protected.rs::Files::checked` 与 `publication.rs::tree_proof` 在安装/升级/卸载便携目录、macOS `.app`、AppImage 时，会对整棵目录树逐个文件调用 `single_file::proof()` 算全量 SHA-256 并强制限制节点数/256MB 单文件上限；软件运行期写配置文件、自更新或目录稍大即报“安装文件已变化”或“安装目录超出恢复校验限制”，拒绝安装、升级和卸载。
   - `uninstall.rs` + `paths.rs` 要求 Windows 官方卸载必须拥有安装时签发的 `official_proof` 且卸载命令/主程序哈希零变化，注册表多视图命中即直接硬拒；此外 `tools.rs::require_path_detached` 在已配置 PATH 时还会直接阻断卸载和重装。
   - `managed.rs` 连“启动应用”路径也受严格收据/身份校验阻断（如 MSIX 启动身份校验失败、系统包入口回查失败直接拒绝启动）。
5. **卸载进入 `.yezi` 隔离区、跨盘失败与升级永久残留 `.yezi-*-recovery-*`**：
   - `review.rs::Operation::isolate` 与 `protected.rs::private_root` 在卸载便携目录、单文件、AppImage、macOS `.app` 甚至桌面快捷方式时，并不删除文件也不走系统回收站，而是全量搬进 `<data_dir>/quarantine/` 永久囤积（残留清理也搬进 `backups/quarantine/`），必须再去设置页二次删备份；且强要求同卷 `rename`，应用装在 `D:\` 时直接因跨盘失败。
   - 升级成功后旧版本被永久留在同级 `.yezi-portable-recovery-*` / `.yezi-overlay-recovery-*` / `.yezi-bundle-recovery-*` / `.yezi-appimage-recovery-*` 隐藏目录中，甚至桌面会留下 `.yezi-rejected-*.lnk`。
6. **跨平台不对称封锁与 UI 死胡同**：
   - Linux RPM 在生产环境硬编码禁止更新与卸载（`permits_bound_rpm_update() == false`）；macOS `.app` 经 Sparkle 自更新后因 `file_proof` 变化被拒绝更新/移除。
   - 双壳 UI 遇到门禁拒绝时只展示技术性错误，缺少清晰的一键逃生操作（如“覆盖安装”、“仅下载”、“打开目录”、“从列表移除”、“刷新状态”）。
7. **安装目录名冗长难认**：
   - `path_utils::sanitize_dir_name` 把每个新安装放进 `<owner>-<repo>-<完整 ID 的 64 位 SHA-256>` 目录（如 `herdrdev-herdr-426d658f…a9d`），用户在资源管理器、终端与 PATH 里都认不出是哪个程序；哈希只为防止不同作者的同名仓库共用目录，而目录归属本可由安装回执证明。

---

## 2. 设计原则：安全底线 vs 易用性边界

本专题**不是撤回所有安全防护**，而是用清晰的产品边界区分**必须死守的底线**与**应该松绑的过度门禁**：

### 必须保留的安全底线（不妥协）
1. **下载完整性防篡改**：上游提供官方 SHA-256 时严格校验，摘要不符（`Tampered`）坚决阻断安装与继续打开；无官方 SHA-256 时保留一次明确的用户确认提示（不静默绕过）。
2. **归档解压安全**：保留防路径穿越（Zip-Slip）、防符号链接越界写、防归档炸弹配额与临时目录原子暂存。
3. **外部资产所有权边界**：
   - 外部包管理器（Scoop / Homebrew / Flatpak / Snap / Nix）托管的程序不直接覆写其受管目录，给出原生更新/卸载命令提示。
   - 绝不对外部自定义目录执行递归删除（`rm -rf`）；只有 YeZi 自己创建并管理的独占便携目录才允许由 YeZi 删除目录内文件。
   - 破坏性删除目录/文件前，仍检查**目标本身**不是符号链接/目录联接。
   - 目录名不构成归属证明：仓库名可能与其他作者同名，只有本应用的安装回执绑定了该目录时，YeZi 才对其升级或删除；没有回执的旧安装只认带完整 ID 哈希的目录。
4. **保留 048 的正面体验改进**：首次取消即生效（S04）、HTTP 响应头空闲超时与慢速大包不被总超时误杀（S04）、跨平台/归档“仅下载”能力（S05-18）、双壳 Toast 去重与错误摘要清洗（S09）、Linux deb 不静默降级与不附带 `autoremove`（S01/S02）。

### 必须拆除或降级的过度门禁（以用户能顺利装/更/卸为第一目标）
1. **选包优先“匹配 + 偏好”，而非“存疑即留空/报错”**：`same_build_line` 降级为排序加分项；用户显式选定的包拥有最高优先级。
2. **外部安装器信任操作系统退出结果 + 尽力而为探测**：安装器正常退出即视作安装流程完成，允许降级使用扫描器/原路径/Release 标签记账，不再因 PE 元数据不全而永久卡死在 `InstallNeedsVerification`。
3. **文件防护只拦真实攻击面，不拦正常 Windows/桌面环境**：放行 `Zone.Identifier`、OneDrive/联接祖先目录、外接盘、>256MB 正常大安装包；去掉静态递归 DLL 图谱硬阻断。
4. **容忍应用运行期状态演进**：便携目录、单文件、macOS `.app`、Windows 官方卸载均允许应用在安装后写入配置或自更新，不以“历史文件全量哈希零漂移”作为升级/卸载前提。
5. **卸载即干净释放，取消 `.yezi` 隔离区囤积**：卸载受管文件直接删除（或交由系统原生回收站），不再搬进 `<data_dir>/quarantine/` 导致跨盘失败和长期占盘；升级临时备份只在切换失败时用于回滚，成功后立即清理，不在磁盘旁残留 `.yezi-*-recovery-*`。
6. **任何异常路径都必须给用户明确的下一步**：绝不把用户困在死锁收据或无按钮报错里。
7. **安装目录用仓库名**：新安装放进 `<安装根目录>/<仓库名>`（如 `herdr`）；该目录已存在且非空（被同名仓库或其他文件占用）、或仓库名在 Windows 上不可用（`con`、`nul`、`com1` 等保留名，或以 `.` 开头/结尾）时，回退到带完整 ID 哈希的目录。被删程序留下的空目录视为可用，发布时只移除空目录、从不替换非空目录。已有安装留在原目录，升级、卸载、PATH 与启动均同时识别两种目录名。

---

## 3. 工单拆解与执行顺序

遵循 [issue-tracker.md](../../docs/agents/issue-tracker.md) 与 [AGENTS.md](../../AGENTS.md) 双壳架构原则（Core 先行，Tauri 与 GPUI 同源消费）：

| 编号 | 工单 | 核心目标 | 依赖 |
| :---: | :--- | :--- | :---: |
| **01** | [01 · 选包推荐与自动更新匹配放宽](issues/01-asset-selection-and-update-matching.md) | 根治 `system_detected`/改名导致“有包却报无匹配”；恢复确定性默认推荐；尊重用户显式选包 | 无 |
| **02** | [02 · Windows 外部安装器务实化与解除收据死锁](issues/02-windows-external-installers-and-reconciliation.md) | 恢复 MSI 交互向导回退与 MSIX 系统安装器回退；取消三重精确字符串匹配硬阻塞与重试死锁 | 01 |
| **03** | [03 · 放宽 Windows 文件系统洁癖检查与静态依赖审查](issues/03-windows-filesystem-and-binary-validation-relaxation.md) | 放行 `Zone.Identifier`、OneDrive/祖先重解析点、>256MB 安装包；拆除静态 DLL 图谱误杀 | 无 |
| **04** | [04 · 便携目录与单文件升级/卸载容忍自修改](issues/04-portable-directory-and-single-file-lifecycle.md) | 允许便携目录/单文件在应用写配置或自更新后正常升级与安全卸载，保留用户配置 | 03 |
| **05** | [05 · 务实化卸载链路与恢复官方卸载能力](issues/05-pragmatic-uninstall-and-external-app-removal.md) | 解除 `official_proof` 历史哈希死锁，恢复旧记录/导入/自更新应用的官方卸载；稳定预览确认态 | 03, 04 |
| **06** | [06 · 拆除卸载进 `.yezi` 隔离区与升级永久备份囤积](issues/06-remove-quarantine-and-dot-yezi-backup-hoarding.md) | 卸载直接清理/走系统回收站（不再搬进 `quarantine/` 导致跨盘失败与占盘）；升级成功后即删 `.yezi-*-recovery-*` | 04, 05 |
| **07** | [07 · Linux 与 macOS 过度门禁对齐松绑](issues/07-linux-and-macos-usability-alignment.md) | 恢复 RPM 更新能力、放宽 AppImage/macOS `.app` 自更新凭据限制、对齐 PKG 与 ELF/Mach-O 检查 | 01, 03, 04 |
| **08** | [08 · 双壳 UI 清晰反馈与用户逃生出口](issues/08-dual-shell-ui-errors-and-escape-hatches.md) | Tauri + GPUI 统一默认选包兜底、简化卸载历史与备份 UI、错误文案人话化并提供逃生出口 | 01, 02, 05, 06 |
| **09** | [09 · 回归测试收敛与真机冒烟验收清单](issues/09-regression-tests-and-native-smoke-checklist.md) | 更新过严旧断言，补齐真实软件场景回归，建立 15 分钟 Windows/macOS/Linux 真机冒烟验收 | 01–08 |

### 并行推进建议
- **第一批（立竿见影解决最痛卡点，可并行）**：`01` + `03`
- **第二批（打通 Windows 全流程装/更/卸并拆除 `.yezi` 隔离囤积）**：`02` + `04` → `05` → `06`
- **第三批（跨平台对齐 + 双壳体验收口 + 回归）**：`07` + `08` → `09`

### 实施结果

| 工单 | 提交 | 结果 |
| :---: | :--- | :--- |
| 01 | `d3ef305d` | 资产按排序选默认包，`same_build_line` 只加分；显式选择本机可用的其他格式时按全新安装规划 |
| 03 | `5bc632d7` | 放行 `Zone.Identifier` 等元数据流、联接祖先目录与大文件；移除静态 DLL 图谱 |
| 02 | `6644732c` | MSI 静默失败回退交互向导；安装器成功退出后按原路径、注册表或名称定位记账，不再永久待核对 |
| 04 | `aaaa864d` | 便携目录、单文件被应用改写后仍可升级与卸载；旧版无回执的 YeZi 便携目录按自身清单移除 |
| 05 | `ca179250` | 卸载使用当前注册项中的官方卸载程序；1602/1223 视为取消，其余失败提示可「从列表移除」 |
| 06 | `4934c980` | 卸载原地删除，不再进 `quarantine/`；升级成功即删除旧版槽位；早期版本保留的备份可在设置页清理 |
| 07 | `deaa2b2f` | RPM 可 `-U` 更新与 `pkexec rpm -e` 卸载；ELF / Mach-O 不再做依赖图检查；macOS `.app` 按 `CFBundleIdentifier` 认定同一产品 |
| 08 | `ed29e261` | 双壳默认选首个可安装资产；待核对可「重新检查」；卸载被拒时给出原因与「打开所在目录 / 打开系统应用设置 / 从列表移除」；无校验确认不受后台盘点影响 |
| 09 | `ff348703` | 补齐 >256 MiB 文件回归，记录全量门禁结果与真机冒烟清单 |
| 补充 | `ae4916dc` | 程序在 YeZi 之外被删除后，重新安装单文件程序会覆盖这条失效记录；冲突检查给出具体原因 |
| 补充 | `ee64d234` | 新安装目录直接用仓库名（如 `herdr`）；该目录已被占用（非空）时回退到带完整 ID 哈希的目录；已有安装不搬家 |
| 补充 | 本提交 | 外部安装器装完后定位到的主程序按 `C:\...` 普通路径记录，不再是 `\\?\C:\...`；卸载匹配也认这种前缀，Orca 这类 NSIS 应用能找到注册的官方卸载程序 |

与上文原则的差异：
- 卸载直接删除文件，没有接入系统回收站。
- RPM 卸载的反向依赖判断交给 `rpm -e` 自身（不加 `--nodeps`），另对 glibc、systemd、rpm 等核心包直接引导到系统包管理器。
- macOS 专属代码未能在本机编译检查，Linux 代码只做了交叉 `check` / `clippy`，均依赖真机冒烟 M1、L1 验证。

---

## 4. 验收标准

1. **核心场景实机零卡顿**（以 Windows x64 为首验目标）：
   - 通过扫描导入的应用（如 `T3-Code`、`asset_name = "system_detected"`）可直接一键更新，不再报“未提供匹配当前操作系统的安装包资产”。
   - 体积 > 256 MB 的安装包（如 417.8 MB Electron 安装包）可正常下载、安装、校验与升级。
   - 带 `Zone.Identifier` ADS、位于 OneDrive 同步目录或非 C 盘的应用可正常安装、升级与卸载。
   - 需要 UAC 的系统级 MSI、带多个入口或常规签名的 MSIX/MSIXBundle、缺少完整 VersionInfo 的 Setup EXE 均能顺利完成安装并正确记账，不陷入永久“待核对”。
   - 32 位便携程序、Electron/Qt/CEF 多 DLL 便携包、以及运行后修改过自身配置的便携应用均可正常安装、原地升级和卸载。
   - 历史记录、扫描导入应用和自更新过的应用均可在用户确认后调用官方卸载程序，外部便携目录提供清晰的“从列表移除 / 打开目录”。
   - 跨盘（如 `D:\`）卸载与清理顺畅通过，卸载不再搬进 `.yezi` / `quarantine/` 永久占盘，升级成功后目录旁不留 `.yezi-*-recovery-*` 残留。
   - 全新安装 `herdrdev/herdr` 落在 `…\yezi-apps\herdr`（自定义安装目录同理）；同名目录被其他内容占用时改用带哈希的目录，且不触碰占用者的文件；原长名目录中的已有安装照常升级与卸载。
2. **双壳与架构门禁全绿**：
   - `cargo test --locked --workspace`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`pnpm check`、`pnpm build`、`pnpm build:demo` 全部通过。
   - 必须完成工单 09 的真机冒烟清单，禁止再次出现“0/4 原生签收即宣称完成”。
