# Issue 12 · 双端交互、文档与跨平台验收

Status: ready-for-agent
Blocked by: 06, 07, 08, 10, 11

[规格](../spec.md) · [执行计划与追踪表](../execution-plan.md)

本工单负责 P2-03、P2-04、P2-12、P3-02、P3-03、P3-05。

## 目标

从实际用户入口验收两端已有能力和新增功能，收齐 41 个问题及单文件需求的交付证据。产品说明只描述已实现的行为。

## 入口与实施

1. 追踪 `crates/yezi-core/src/services/{installer_uninstall,installer_install,installer_query,facades}.rs` 至 `apps/tauri/src-tauri/src/{commands,lib}.rs`、`apps/tauri/src/services/api/installer.ts`、`apps/tauri/src/demo/tauri-mock.ts` 和 `apps/gpui/src/stores/app_store/install.rs`。核实新旧入口、错误、事件及每个返回变体。命令只薄转发，不在 UI 推断归属、路径安全或恢复资格。
2. Tauri 重点检查 `app/hooks/useInstallState.ts`、`App.tsx`、`app/UninstallReviewDialog.tsx`、`views/InstalledView.tsx`、详情操作、导入和 `views/SettingsView/sections/UninstallHistoryRow.tsx`。GPUI 检查 `shell/{main_shell,uninstall_review}.rs`、`modals/modal_host.rs`、`stores/library_store.rs`、安装列表与详情、`views/settings/{storage,uninstall_history}.rs`。主流程与历史重扫统一排队，避免同时出现两个可提交确认层。
3. 绑定请求、实例和预览世代。操作进行中禁重复提交，迟到的成功不能移除后来重装的行，迟到的错误不能覆盖下一项。用户取消、关闭、Esc、窗口退出逐层撤销。执行中保持状态可追踪。重扫成功与历史刷新失败分别展示，恢复成功后刷新失败不能要求用户再恢复一次。
4. 使用 Tauri ModalShell 和 GPUI 的统一模态焦点机制。限制 Tab、Shift+Tab、Esc 与底层快捷键，关闭后恢复原焦点。确认默认不选中残留、默认普通卸载。区分程序删除、仅取消纳管、外部单文件删除授权和配置清理。完整路径可核对，CLI 可选择工作目录，PATH 修改明确选择。
5. 两端按 [通知规范](../../../docs/guides/notifications.md) 展示持久错误、取消、部分成功及待核对状态，避免重复提示。无关刷新不清除失败。统一复选框、矢量图标与 [数量规范](../../../docs/guides/count-display.md)。历史分页并展示安装版本、时间、原目标、备份位置与状态、已占空间、可用动作。损坏行独立给出原因。
6. 同步四份中英文 locale 和 Demo。提示回收不能完成时会停止、恢复不会覆盖现有值、备份含私密数据、普通数据导出不含恢复依据、purge 的维护脚本边界。禁止给出无条件可恢复或用户数据绝对不变的承诺。修复 `storage.rs` 新增行格式，保留无关基线。更新 `docs/guides/uninstall.md`、`docs/README.md`、必要的领域术语及 ADR 引用。执行阈值以共享源为准。

## 验收

- [ ] 两个客户端各有覆盖真实交互的边界测试。列表和详情两种入口、两个不同应用延迟乱序、单应用重复点击、撤销票、下一弹窗状态、Tab、Esc、Ctrl+K、底层详情、窗口关闭、取消授权和部分失败均有断言。GPUI 测试渲染确认层与历史操作，不只直接调用 finish 方法。
- [ ] Tauri 保留取消不移除、原始启动错误分类、过期列表不复活、未选项不提交、恢复二次确认等断言。验证请求键、命令注册、返回字段、Demo、主题与中英文。GPUI 验证无关 Store 通知后错误仍在，以及重扫成功后历史查询失败。
- [ ] 从两端运行离线单文件生命周期，包含首次安装、共享目录纳管、更新保留改名、终端启动、取消纳管、明确授权卸载、恢复与重装。Herdr Windows 运行库和兄弟工具始终保留正确归属。
- [ ] 依[执行计划第 4 节](../execution-plan.md)核对全部门禁。逐项给出测试名称或证据、实测平台、剩余缺口。未通过、被跳过和仅交叉编译的场景必须区分。实施结束遵守根 AGENTS.md 的停止规则。

## Comments
