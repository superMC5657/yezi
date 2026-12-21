# Issue 02: Windows 外部安装器务实化与解除收据死锁

Status: resolved
Blocked by: 01

## 背景与痛点

048 在 Windows 外部安装器路径上叠加了四重过严门禁，导致大量常见 Windows 安装包无法顺利安装或更新：
1. **MSI 删除交互向导回退**（`platform/windows.rs::install_msi`）：只执行非提权 `msiexec.exe /i <path> /qn /norestart`，需要 UAC 管理员权限或必填向导参数的 MSI 直接返回 `1603`/`1625` 报错失败。
2. **MSIX/MSIXBundle 删除系统打开回退**（`platform/windows.rs` + `capabilities.rs` + `appx_native.rs`）：仅在非提权标准用户 + WinRT `RequestAddPackageAsync` 可用 + 单 Application 入口 + 签名满足时才允许安装，否则直接降级为 `RequiresWindowsAppInstaller`（仅下载）。
3. **安装后“三重精确字符串举证”脱离真实软件生态**（`external_identity.rs` + `external_check.rs` + `engine.rs`）：
   - 要求安装包 PE VersionInfo 同时包含 `ProductName` + `CompanyName`；
   - 要求注册表 `DisplayName` / `Publisher` 与其**完全相等**（现实里安装包常写 `"App Setup"`，注册表写 `"App 1.2.3"`）；
   - 要求安装后主程序同时包含 `ProductName` + `CompanyName` + `InternalName` 且版本号与 GitHub Release tag 精确相等；
   - 任一条件不满足，即使安装器返回退出码 `0` 且软件已安装成功，仍强制判 `InstallNeedsVerification`（待核对）。
4. **未决收据锁死重试与取消误判**：
   - `external_check.rs::Receipt::prepare` 发现历史未决收据时，换资产重试会直接返回 `InstallNeedsVerification` 而不启动安装器；
   - `platform/windows.rs::postlaunch` 把向导取消（`1602`/Inno `2`/`5`/NSIS `1`）一律转为 `InstallNeedsVerification` 而非干净的 `Cancelled`；
   - MSI 更新前若无法在注册表唯一反查到 `ProductCode` + `UpgradeCode` 关联，直接拒绝启动 `msiexec`。

## 修改范围

- `crates/yezi-desktop/src/installer/platform/windows.rs`
- `crates/yezi-desktop/src/installer/capabilities.rs`
- `crates/yezi-desktop/src/installer/engine.rs`
- `crates/yezi-desktop/src/installer/external_check.rs`
- `crates/yezi-desktop/src/installer/external_identity.rs`
- `crates/yezi-desktop/src/installer/appx_receipt.rs`
- `crates/yezi-desktop/src/installer/managed.rs`
- `crates/yezi-core/src/installer_e2e_windows_handoff.rs`

## 实施要求

1. **恢复 MSI 交互向导回退（`platform/windows.rs::install_msi`）**：
   - 保持 `msiexec /i <path> /qn /norestart` 优先静默安装；
   - 返回 `0` 视为成功，`1641`/`3010` 视为安装成功且提示建议重启（不再二次拉起向导），`1602` 返回 `AppError::cancelled`；
   - 当静默安装返回其他非零码（如 `1603`/`1625`/权限不足）时，自动回退拉起交互式 `msiexec /i <path>`（允许系统正常弹 UAC 与向导），向导退出 `0`/`1641`/`3010` 视为完成，`1602` 视为取消。
2. **恢复 MSIX/MSIXBundle 系统安装器回退并解除 `observed_selection` / 启动锁死（`platform/windows.rs`、`capabilities.rs`、`engine.rs`、`managed.rs`）**：
   - 在 Windows 上，`.msix`/`.msixbundle`/`.appx`/`.appxbundle` 恢复为可尝试安装（不再因 `appx_native::available() == false` 被降级为仅下载）；
   - 优先使用 `appx_native::request`（若可用且前置校验通过），不满足条件时平滑回退到 `ShellExecuteExW("open")` 交由系统 App Installer 处理，并明确区分用户取消（`1223`/`1602`）与启动失败；
   - 移除 `engine.rs` 中针对外部更新过的 MSIX/AppX（`appx_receipt::IMPORTED`）强制要求 `binding_token` 与详情快照精确一致才允许更新的死门禁；
   - 在 `managed.rs` 启动路径中，若已记录有效可执行路径或 AUMID，放宽启动前二次收据核验，不再因收据状态变化拒绝启动已安装应用。
3. **取消 Setup EXE / MSI 的启动前硬阻断与事后三重精确匹配死锁**：
   - 移除 `engine.rs` 中 MSI 更新前必须先匹配注册表 `ProductCode`/`UpgradeCode` 才允许启动安装器的硬拦截；
   - 外部安装器退出码明确为取消（`1223`、`1602`、Inno `2`/`5`、NSIS `1`）时返回 `AppError::cancelled` 并结束收据，不留死锁收据；
   - 外部安装器退出码为 `0`（或 `1641`/`3010`）后，按以下务实优先级确认安装结果：
     1. 优先用 `external_check::observe` 获取精确注册与版本证据；
     2. 若精确证据未命中（例如缺失 `CompanyName`/`InternalName` 或 `DisplayName` 含版本号），自动回退到既有 `AppScanner` / 注册表模糊定位 / 原 `existing.install_path` 存在性检查；
     3. 只要定位到有效可执行入口（或更新场景原入口仍存在），即正常落库为已安装（版本优先取探测到的新版本，无版本资源时取 Release `latest_version`），不再判失败或卡死在 `InstallNeedsVerification`；
     4. 仅在安装器退出后**完全找不到任何可执行入口**时才返回 `InstallNeedsVerification` 提示用户核对/手动关联。
4. **解除 `Receipt::prepare` 重试死锁**：
   - 当用户显式发起新一轮安装/更新（尤其是更换了资产或新版 Release）时，允许覆盖/作废旧的 `install_needs_verification` 收据并正常执行新安装，禁止永久卡死。

## 验收标准

- [x] 模拟 MSI 静默返回 `1603` 时自动回退交互式向导并能完成安装；返回 `3010`/`1641` 不二次拉起向导；返回 `1602` 干净返回取消状态。
- [x] Setup EXE 缺少 `CompanyName`/`InternalName` 或 `ProductName` 与注册表 `DisplayName` 不一致时，退出码 `0` 后通过常规探测正常完成安装与记账，不再卡在 `InstallNeedsVerification`。
- [x] 存在历史 `install_needs_verification` 收据时，用户重试或选择其他资产可正常重新发起安装。
- [x] Windows 下 `.msix`/`.msixbundle` 在不满足 `appx_native` 严苛条件时可回退系统安装器打开，不被降级为不可安装。
- [x] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::platform installer::external` 与 `cargo test --locked -p yezi-core --lib -- installer_e2e`。

## Comments

- `platform/windows.rs`：MSI 先 `/qn`，`0` 完成、`1641/3010` 为需重启（不再拉向导）、`1602/1223` 为取消，其余非零码回退交互式 `msiexec /i`（可弹 UAC）且只回退一次（`msi_step`）。`postlaunch` 把 `1602/1223`、Inno `2/5`、NSIS `1` 映射为 `AppError::Cancelled`。新增 `open_app_package` 经 `ShellExecuteExW("open")` 交给系统 App Installer。
- `capabilities.rs`：Windows 上文件名即为 MSIX/AppX 包的资产恒可尝试安装（`RequiresInspection`），不再依赖 `appx_native::available()`；仅“URL 才暴露包格式”的伪装资产仍为仅下载。`engine::run_external_installer` 先尝试 `appx_native::request`，`NotStarted/Rejected` 回退系统安装器，`Cancelled` 为取消。
- `engine.rs`：删除 `IMPORTED` 包更新的 `binding_token` 精确快照门禁（`download.rs` 同步删除强制刷新/过期拒绝）、AppX 清单与唯一实例的启动前核对、MSI 更新前 `ProductCode/UpgradeCode` 反查门禁；`pkg/rpm` 的系统身份门禁留给 07。
- `external_check.rs`：收据新增 `exited`（安装器成功退出才置位）；`locate` 先走精确 `observe`，失败后依次用原路径、产品注册表行、`ExternalEvidenceReader.located`（按应用名/仓库名做字母数字归一的 `DisplayName` 包含匹配）定位入口，取最新入口；版本取文件版本资源（`reader.version`）否则 Release 标签。重启待定（`restart_required`）与安装结果未知的收据只接受精确证据。`Receipt::prepare` 只对“同一下载的待重启收据”重放，其余旧收据一律被新一轮安装覆盖，不再返回 `InstallNeedsVerification` 锁死。`reconcile_one` 同样使用 `locate`。
- `managed.rs`：MSIX 启动在绑定身份校验失败时回退 `explorer.exe shell:AppsFolder\<AUMID>`；无绑定时走通用启动路径而非拒绝。
- 回归：`msi_silent_failure_falls_back_to_the_wizard_once`、`installer_cancellation_is_a_clean_cancel_not_a_pending_install`、`loose_display_names_match_versioned_and_spaced_registry_names`、`windows_app_packages_install_through_the_system_without_inheriting_removal`、`setup_exe_without_version_info_records_a_located_install_and_retries_freely`（取消→待核对→重试成功，安装器共启动 3 次）、`windows_app_packages_reach_the_system_installer_and_stay_pending_until_registered`（取代仅下载断言）；`e2e_external_installer_update_must_change_the_recorded_program` 改为断言成功退出后按观测版本记账。
- 本机 Windows：`cargo test -p yezi-desktop -p yezi-core` 全绿，clippy 通过。真实 MSI/UAC 与 App Installer 交互未在本会话实机执行，归入 09 冒烟。
