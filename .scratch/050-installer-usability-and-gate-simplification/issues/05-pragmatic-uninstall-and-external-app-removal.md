# Issue 05: 务实化卸载链路与恢复官方卸载能力

Status: ready-for-agent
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

- [ ] 扫描导入的 Windows 系统应用（无 `official_proof`）和自更新导致主程序哈希变化的应用，均可在预览确认后正常调起官方卸载程序并完成卸载。
- [ ] 非法卸载命令（相对路径、非 `.exe`、含控制字符、无有效 ProductCode 的 `msiexec`）依然被拦截。
- [ ] 用户在官方卸载向导点击取消或拒绝 UAC 时返回 `Cancelled`，保留原记录且不卡 `NeedsReview`。
- [ ] 外部非独占便携目录仍然绝不触发目录删除，明确引导“从列表移除”。
- [ ] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::uninstall`、`cargo test --locked -p yezi-core --lib -- installer_e2e`。

## Comments
