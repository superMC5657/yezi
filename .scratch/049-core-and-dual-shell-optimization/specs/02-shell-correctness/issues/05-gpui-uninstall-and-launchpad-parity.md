# Issue 05 · 对齐 GPUI 卸载审阅/历史交互与广场预览时间戳

Status: ready-for-agent
Blocked by: 01

[S02 · 交互对齐、短超时与启动维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）。直接后续为 [26](../../08-shared-models/issues/26-unified-locales-and-design-tokens.md)（S08）、[27](../../08-shared-models/issues/27-shared-domain-models-in-yezi-model.md)（S08）。

## 目标与复现输入

双壳对照审计发现 6 处具体行为分叉：
1. GPUI `uninstall_review.rs:332-334` 忽略 `UninstallOutcome::NeedsReview { message }` 中的 `message` 详情，Tauri 完整展示警告与消息。
2. GPUI `uninstall_review.rs:309-314` 忽略 `open_leftover_directory` 返回 `Ok(false)`，未反馈 `uninstall_review.open_failed`。
3. GPUI `uninstall_review.rs:157-159` 将 `LifecycleAction::Restore` 与 `DeleteBackup` 折叠成通用文案，缺少专属影响与危险确认文案。
4. GPUI `uninstall_history.rs:245` 用 `if let Some(path) = &r.backup { ... } else if r.can_rescan { ... }` 使「还原/删备份」与「重新扫描」互斥，而 Tauri 允许独立操作。
5. GPUI `uninstall_history.rs:5,131` 使用 `PAGE = 25` 且仅在 `rows.len() < 25` 时禁用下一页，当总条数恰好为 25 的倍数时会翻出空白页（Tauri 用 `PAGE + 1` 探页避免空白页），且时间戳显示 UTC 而非本地时间。同时 Tauri `UninstallHistoryRow.tsx` 缺少 GPUI 已有的「复制备份路径」按钮。
6. GPUI `utils/launchpad_submit.rs:135` 构建预览卡片时硬编码 `launched_at: "2026-01-01T00:00:00Z"`，而非当前时间。

## 生产入口

- `apps/gpui/src/modals/uninstall_review.rs:150-175, 305-340`
- `apps/gpui/src/views/settings/uninstall_history.rs:1-270`
- `apps/gpui/src/utils/launchpad_submit.rs:125-150`
- `apps/tauri/src/components/UninstallReviewDialog.tsx:50-135`
- `apps/tauri/src/components/UninstallHistoryRow.tsx:1-125`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **GPUI 卸载审阅弹窗**：展示 `NeedsReview { message }`；处理 `open_leftover_directory` `Ok(false)` 提示错误；为 `Restore` 与 `DeleteBackup` 分别渲染专属影响说明与确认按钮文案（补齐 GPUI 缺失 locale 键，名称与 Tauri 保持完全一致）。
2. **GPUI 卸载历史列表**：解除 `backup` 与 `can_rescan` 互斥；采用 `PAGE + 1` 探测 `has_next`（统一页长或保持分页契约清晰）；将时间展示改为本地时区格式。
3. **Tauri 卸载历史行**：在 `UninstallHistoryRow.tsx` 补齐「复制备份路径」按钮及对应 `zh-CN`/`en-US` 键（沿用既有图标按钮规范与 `countDisplay` 规范）。
4. **GPUI 广场投稿预览**：将硬编码 `"2026-01-01T00:00:00Z"` 改为当前 UTC ISO-8601 字符串（单测可注入时钟或格式断言）。

## 实施验收清单

- [ ] GPUI 单测覆盖 `NeedsReview { message }` 展示、`open_leftover_directory` 返回 `Ok(false)` 提示、`Restore`/`DeleteBackup` 差异文案。
- [ ] GPUI 卸载历史单测覆盖 `backup.is_some() && can_rescan` 同时展示操作入口，以及总条数恰好为页长倍数时禁用下一页。
- [ ] Tauri `UninstallHistoryRow` 单测验证存在备份路径时可点击复制备份路径并反馈成功。
- [ ] GPUI `launchpad_submit` 单测验证 `launched_at` 为合法动态 ISO-8601 时间戳而非常量 `2026-01-01`。

## 边界与交付

保持卸载核心状态机与权限边界不变，仅对齐 UI 表现与交互完整度。

## Comments
