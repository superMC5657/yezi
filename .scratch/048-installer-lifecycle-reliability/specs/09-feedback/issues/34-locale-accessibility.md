# Issue 34 · 取消提示随语言切换，长错误可完整访问

Status: ready-for-agent
Blocked by: 33

[S09 · 双壳反馈、错误分类与可访问性](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P3-02**。直接前置为 [33](33-error-summary.md)。直接后续为 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

取消提示在任务完成时翻译并存储。语言切换后旧语言残留，GPUI 列表截断长错误无法完整读取。

## 生产入口

- `apps/tauri/src/{app/hooks/useInstallState.ts:209,views/InstalledView/DownloadTaskRow.tsx,components/AppDetailModal/InstallActions.tsx}`
- `apps/gpui/src/{stores/app_store/install.rs:95,views/installed/download_task_row.rs:239,modals/app_detail/install_actions.rs}`

行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 任务保存结构化阶段、原因及参数。渲染时按当前 locale 生成应用文案，第三方原始诊断保留原文。
2. 列表保留摘要，详情或展开操作提供完整的已脱敏诊断及复制能力。按钮可键盘操作，具备可读标签和焦点返回。
3. 保持进度条的可访问名称、未知长度省略数值及错误状态通知。不增加弹窗层级。

## 实施验收清单

- [ ] 同一任务执行中、取消后和重新打开时切换中英文，两个壳标题和状态即时刷新，第三方诊断仍可阅读。
- [ ] 长依赖清单、无空格长路径、窄窗口和放大字号时主操作不被挤出，能完整查看及复制。
- [ ] 组件测试核对键盘打开与关闭详情、焦点返回及未知进度、传输完成和安装失败的可访问语义。真实辅助技术验证交给 35–38 的 [C6](../../10-native/spec.md#common-tests)。

## 边界与交付

覆盖 Tauri 与 GPUI 两套语言资源，保留中英键一致性。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
