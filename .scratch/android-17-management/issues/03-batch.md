# Android 17-03 · 流式检查与全部更新

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [17-02](./02-rules.md)

## 交付

保留上次完整快照，展示逐项进度、失败和完成汇总。全部更新先预览、勾选，再经 04–07 逐项核对，系统确认串行处理。

桌面行为参照 `check_for_updates`、`get_cached_updates`，批量选择和取消对照 [Tauri 更新列表](../../../apps/tauri/src/views/InstalledView.tsx) 与 [GPUI 全部更新](../../../apps/gpui/src/views/installed/update_all.rs)。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 批量预览可核对勾选数和逐项版本。系统确认返回后显示当前项、已完成与失败项，重试不遮挡取消。
- [ ] 预览后安装能力失效，停止提交剩余项，保留已提交项的真实对账结果。
- [ ] 排除叶子自身、锁定或隐藏的记录和当前被跳过的版本。预览后规则或来源变化时重新核对清单。
- [ ] 单项失败可单独重试。换仓或目标变化需重选，取消剩余项不回滚已成功项目。
- [ ] 回前台重建进度。迟到结果不替换新快照，重复点击不重复发起系统会话。

## Comments
