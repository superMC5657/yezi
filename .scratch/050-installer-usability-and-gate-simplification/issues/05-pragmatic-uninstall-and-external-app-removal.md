# Issue 05: 务实化卸载链路与恢复官方卸载能力

Status: resolved
Blocked by: 03, 04

## 背景与痛点

目前卸载体验在 Windows 上几乎步步受阻：
1. **历史安装、扫描导入与应用自更新后全部拒绝官方卸载**（`uninstall.rs::windows_binding`、`identify_official`）：
   - 强校验 `instance.layout == "official"` 且 `instance.file_proof` 存在；
   - 强校验当前注册表卸载命令、卸载器 EXE 哈希、主程序 EXE 哈希拼成的 `official_binding_digest` 与当初安装时一字不差；
   - 只要应用是扫描导入的、旧版本 YeZi 装的、或者软件自己后台更新过一次（主程序哈希变了），点击卸载立刻报错 `"缺少来自原始安装的卸载身份"` 或 `"原始安装或官方卸载程序已变化"`。
2. **MSIX/AppX 卸载无直接操作出口**：直接抛出一段文字报错，既不能打开系统“应用和功能”页面，也无法平滑从列表移除。
3. **预览审批令牌过脆**（`review.rs`、`uninstall.rs`）：
   - 用户打开卸载确认窗后，后台盘点/刷新或轻量 revision 变动就导致一次性 token 失效，点击确认卸载直接报错要求重来；
   - `official_completion` 在官方卸载程序成功退出后，若注册表缓存清理稍有延迟或残留目录未立刻消失，容易把已完成的卸载卡在 `NeedsReview` 并长期滞留在已安装列表。

## 修改范围

- `crates/yezi-desktop/src/installer/uninstall.rs`
- `crates/yezi-desktop/src/installer/review.rs`
- `crates/yezi-desktop/src/installer/tools.rs`
- `crates/yezi-desktop/src/installer/terminal.rs`
- `crates/yezi-desktop/src/installer/platform/windows.rs`
- `crates/yezi-desktop/src/installer/paths.rs`
- `crates/yezi-core/src/services/installer_uninstall.rs`

## 实施要求

1. **恢复基于实时注册表 + 用户确认的 Windows 官方卸载（含 `paths.rs` 去重容错）**：
   - 不再要求必须拥有历史 `layout == "official"` 与当年 `official_binding_digest`；
   - 放宽 `paths.rs::Registration::for_app`：当多个注册表视图/子键指向同一卸载命令或同一 MSI 产品代码时，按优先匹配 `install_path` / 宿主架构视图去重选择，不再直接硬拒（`"多个注册项指向相同命令"` / `"官方卸载命令未绑定原始产品代码"` / `"同一 MSI 产品代码出现在多个安装范围"`）；
   - 卸载预览阶段按实时注册表（优先路径/产品匹配）或既有合法 `uninstall_command` 解析官方卸载程序，**保留安全底线**：
     - 卸载可执行文件必须是存在的本地绝对路径 `.exe` 或系统 `System32\msiexec.exe`（带有效 MSI ProductCode），拒绝控制字符与引号不配对的命令；
     - 在预览面板清晰展示即将执行的官方卸载程序路径/名称，由用户显式确认后调用；
   - 扫描导入应用、历史记录、自更新过的应用均可经此流程正常调起官方卸载程序。
2. **优化官方卸载完成判定（`run_official_uninstaller` / `official_completion`）**：
   - 官方卸载程序未启动或用户取消 UAC（`1223`）/ 取消向导（`1602`）时，明确返回 `Outcome::Cancelled`，保留安装记录；
   - 官方卸载程序正常退出（退出码 `0`）且主程序已不存在或注册表卸载项已消失（给予短轮询缓冲，兼容 Inno/NSIS 异步自删子进程），干净判定 `Outcome::Done` 并清理本地纳管记录；
   - 仅在卸载程序明显异常退出且主程序仍在时，返回可读的提示并允许用户选择「重新检查」或「仅从列表移除」。
3. **改善 MSIX/AppX 与外部无卸载程序应用的引导**：
   - 对于 MSIX/AppX 应用，提供明确的系统设置跳转能力（或明确区分“打开 Windows 应用设置”与“仅从列表移除”），不再仅以错误态硬拒；
   - 对于外部便携目录（非 YeZi 独占目录）且无官方卸载器时，继续坚持**绝不递归删除外部目录**的底线，在预览中清晰提供「从列表移除」与「打开所在目录」。
4. **稳定卸载预览令牌生命周期并自动解绑 PATH**：
   - 仅在目标应用自身发生实际安装/更新/卸载/删除变更时使预览 token 失效；普通的后台只读盘点或无关刷新不得作废用户正在确认的卸载弹窗；
   - 移除 `uninstall.rs` / `engine.rs` 中 `tools::require_path_detached` 对卸载和重装的硬阻断：卸载已配置 YeZi 用户 PATH 的 CLI 应用时，自动顺手撤销 YeZi 创建的该 PATH 绑定/命令入口（不影响用户目录中其他程序），不再逼用户先手动去解绑 PATH 才能卸载。

## 验收标准

- [x] 扫描导入的 Windows 系统应用（无 `official_proof`）和自更新导致主程序哈希变化的应用，均可在预览确认后正常调起官方卸载程序并完成卸载。
- [x] 非法卸载命令（相对路径、非 `.exe`、含控制字符、无有效 ProductCode 的 `msiexec`）依然被拦截。
- [x] 用户在官方卸载向导点击取消或拒绝 UAC 时返回 `Cancelled`，保留原记录且不卡 `NeedsReview`。
- [x] 外部非独占便携目录仍然绝不触发目录删除，明确引导“从列表移除”。
- [x] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::uninstall`、`cargo test --locked -p yezi-core --lib -- installer_e2e`。

## Comments

- 官方卸载：`windows_binding` 不再要求 `layout='official'` 与安装时的 `official_binding_digest`。预览时按实时注册表解析卸载程序；注册表匹配不到时退回记录中的 `uninstall_command`。不再要求记录中的命令与当前注册表一致。安全底线不变：命令不得含控制字符、引号必须配对，程序必须是本地绝对路径的 `.exe`，或带有效 ProductCode 的系统 `msiexec /x`（新增回归 `official_uninstaller_must_be_a_local_program_or_a_product_removal`）。
- 修复：`System32\msiexec.exe` 是组件存储的硬链接，过去在 `file_proof` 的硬链接检查处必然失败，导致所有 MSI 卸载都不可用。现在按系统位置识别（`SYSTEM_MSIEXEC`），不再固定其字节。
- 主程序凭据改为可选：主程序已自更新或已消失时仍可调起卸载程序。确认执行时只比对卸载程序本身（注册项、路径、参数、卸载程序凭据）。
- `paths.rs`：同一命令出现在多个视图或范围时视为同一个卸载程序，优先选择指向本安装路径的注册项，其次选原生 64 位视图。不再因「多个注册项指向相同命令」或「同一 MSI 产品代码出现在多个安装范围」而拒绝。若注册项键名本身就是 ProductCode，必须与命令里的一致（防止卸载错产品）；InstallShield 等自由命名的键名放行。单个注册项不可读或是链接时跳过，不再让整次枚举失败。
- 完成判定：UAC 被拒（启动前或向导内 1223）以及向导取消（1602）返回 `Cancelled`，保留记录，不进入 `needs_review`。退出码 0/1641/3010 之后最多轮询 10 秒：主程序消失或注册项消失即为 `Done`。干净退出但两者都还在，按取消处理。异常退出且主程序仍在时返回 `NeedsReview`，提示「可重新检查，或选择「从列表移除」」；异常退出但主程序已消失，按已卸载处理。
- MSIX/AppX：统一提示「请在 Windows 设置 › 应用中卸载，或选择从列表移除」。新增 `platform::windows::open_installed_apps_settings`（`ms-settings:appsfeatures`）、服务 `system::open_installed_apps_settings` 和 facade `open_installed_apps_settings`；两个外壳的按钮接线留给 Issue 08。
- 预览令牌：确认时只比对决定删除对象和删除方式的字段（`app_id`、路径、安装方式、范围、`installed_at`、卸载命令），后台盘点刷新名称、图标、版本不会让确认失效。有效期从 5 分钟延长到 30 分钟。
- PATH：卸载和重新安装前不再要求用户手动撤销 PATH。确认后由 `tools::detach_path` 自动撤销 YeZi 为该安装创建的 PATH 条目或命令链接。Windows 撤销条目时不再固定程序字节，自更新后的程序也能撤销。若撤销后官方卸载被取消，PATH 条目不会自动恢复，需要时可在程序操作中重新添加。
- 外部非独占目录的删除规则未改：仍然只删除被授权的单个文件，绝不递归删除目录。预览里「打开所在目录」的入口属于外壳 UI，留给 Issue 08。
- 未覆盖：真实注册表、UAC、Inno/NSIS/MSI 卸载程序，以及真实用户 PATH 的撤销，在本机测试中都无法安全模拟，留待 Issue 09 的维护者冒烟清单。
- 验证：`cargo test -p yezi-desktop -p yezi-core --no-fail-fast` 全部通过（core 210、desktop 302，3 ignored）；clippy `-D warnings` 无告警。
