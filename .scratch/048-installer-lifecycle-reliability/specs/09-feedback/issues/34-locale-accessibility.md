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

- [x] 同一任务执行中、取消后和重新打开时切换中英文，两个壳标题和状态即时刷新，第三方诊断仍可阅读。
- [ ] 长依赖清单、无空格长路径、窄窗口和放大字号时主操作不被挤出，能完整查看及复制。
- [x] 组件测试核对键盘打开与关闭详情、焦点返回及未知进度、传输完成和安装失败的可访问语义。真实辅助技术验证交给 35–38 的 [C6](../../10-native/spec.md#common-tests)。

## 边界与交付

覆盖 Tauri 与 GPUI 两套语言资源，保留中英键一致性。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

**S09 · 可访问性与语言**。5f28de50 起，任务只存取消阶段，两壳按当前语言显示；供应商诊断保留脱敏原文。Tauri 真下载行切换中英并重新打开，同一实例仍给出正确语言；长且不含空格的诊断全文在已有错误状态内。同一下载详情名称只激活一次；真实 ModalShell 在鼠标、Enter、Space 打开后接受 Escape 并将焦点还给原名称。红灯为名称鼠标单击打开次数 0，修复后行与模态两套 Vitest 26/26，含不定进度省略数值、传输完成 100、失败通知及不保留进度。TypeScript 类型检查通过。GPUI 给现有名称和进度/错误文本绑定键盘与辅助技术语义；`keyboard_opens_existing_task_detail_without_firing_neighbor_actions` 待集成 Linux 无头运行。
**未闭合项 / 控件边界**：GPUI 安装管理 → 失败下载 → 应用详情的长诊断保存在现有字符串中，但列表会截断；详情是普通文字节点，未找到像 README 或历史页那样可直接沿用的复制命令。不能据此声明键盘复制/屏幕朗读已通过。最小后续方案是允许现有诊断文本支持原生选择和标准复制，不另建弹窗；需要改变文本控件时按总计划留给人工决定。双壳原生窄窗口、放大字号和真实屏幕阅读器见 35–38/C6，不以 jsdom 或模型测试代替。

集成候选 2bb3fee3：GPUI 的 keyboard_opens_existing_task_detail_without_firing_neighbor_actions 在 Linux 无头事件处理中通过。未在两个原生窗口验证长行选择与复制、系统屏幕阅读器、放大字号，不替代 C6。

补验（bb04899d 后）：同一 Tauri 实际详情组件从传输中切语言、授权取消后反向切换、关闭重开，再语言切换时保留长供应商原文；详情+下载行 19/19。GPUI 既有列表和详情继续复用各自原节点，给进度语义指定可读名；未知不设数值，确实转入安装时传输为 100，失败为告警。无脑添加复制入口不在本单授权内；未将长行复制、窄窗口+大字、原生辅助技术计作已验。

现有 Tauri 详情告警文本恢复标准选择和复制；Tab 聚焦后 Ctrl/Cmd+C 选取整条已脱敏诊断，不拦截浏览器原生复制，焦点离开后清除该文本的选区。真实 React 组件与 ModalShell/下载行三套 41/41、tsc 通过，包括长无空格原文完全匹配。未将 jsdom 选区测试视作操作系统剪贴板或原生读屏证据。隔离 Xorg 未能建立本地显示 socket，原生窄窗口、大字号和系统剪贴板仍待 C6；GPUI 文本节点仍无标准选择，替换其控件需服从执行计划约束。

69479385 已覆盖 Tauri 原有告警节点标准选择与键盘复制的 DOM 语义；真实 Xorg 无可用本地显示 socket，不能把选区等同系统剪贴板。GPUI 现有详情文本不支持原生选择；可见的新增复制按钮、菜单或交互入口超出既有控件范围，不改。数值进度、错误告警与键盘打开已有 Linux 无头/组件证据；跨壳同一任务、实际关闭后的焦点恢复、窄窗/大字号与读屏剩余部分仍由 35–38/C6 核验。保留未完整通过的原始验收项。

873727c6、5e911482：前述 GPUI 复制阻塞现由既有标准 Copy 动作解决，不增加控件、菜单或弹窗。360 像素宽、Large 字号的真实 GPUI 无头布局内，聚焦原错误文本后标准复制得到完整脱敏原文；实际 ModalHost 由键盘打开并通过 Escape 归还原 FocusHandle。同一任务在执行、授权取消和重开时进行中英文互换，列表与详情共 12 次绘制检查；Tauri 实际组件同一任务重开及切换定向 7/7。两壳已核对未知进度、文件传完及失败告警的组件语义；系统读屏/剪贴板未测，真实 Tauri 窄窗大字号的几何也未取得，不标第二项。

**第二项复现与人工决定**：`python3 scripts/test-narrow-tauri-detail.py --chromium <Chromium 路径>` 在 360×640、真实最大字体和 125% 应用缩放，加载原 React AppDetailModal、生产 CSS 与现有滚动容器；仅回环，未启动原生 WebView。16 个依赖名加 280 字符连续路径时，标准键盘复制回读 547 个原文字符，Escape 恢复原焦点。操作区没有横向溢出，但主按钮初始矩形 (209.20, 1282.05, 79.80, 35) 完全低于窗口；Tab 能将它滚回 y=484.05，不能视作初始可见。`--require-initial-visibility` 可复现未满足的验收。743daa96 实际 GPUI 完整 360×640 Large 详情的长依赖、无空格路径、主按钮边界及标准复制已通过。单纯更改语义/焦点不解决两个内容块顺序造成的高度问题。请人工决定是否准许调整窄窗安装操作栏，使原按钮在长诊断前保持可见、诊断仍在既有滚动区完整可读；未交付 CSS 或布局改动。此边界与真实系统读屏 C6 分开。
