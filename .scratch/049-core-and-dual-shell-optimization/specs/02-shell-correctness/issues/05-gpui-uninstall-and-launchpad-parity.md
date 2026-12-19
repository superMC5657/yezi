# Issue 05 · 对齐 GPUI 卸载审阅/历史交互与广场预览时间戳

Status: resolved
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

- [x] GPUI 单测覆盖 `NeedsReview { message }` 展示、`open_leftover_directory` 返回 `Ok(false)` 提示、`Restore`/`DeleteBackup` 差异文案。
- [x] GPUI 卸载历史单测覆盖 `backup.is_some() && can_rescan` 同时展示操作入口，以及总条数恰好为页长倍数时禁用下一页。
- [x] Tauri `UninstallHistoryRow` 单测验证存在备份路径时可点击复制备份路径并反馈成功。
- [x] GPUI `launchpad_submit` 单测验证 `launched_at` 为合法动态 ISO-8601 时间戳而非常量 `2026-01-01`。

## 边界与交付

保持卸载核心状态机与权限边界不变，仅对齐 UI 表现与交互完整度。

## Comments

- 改前 7551b2b2：Tauri 卸载历史原有 5 测通过；在未改组件的情况下加入「复制原样 Unicode 路径并反馈」用例，真实挂载后因没有按钮而失败。源码复核确认 GPUI 已通过 `removal_notice()` 显示 NeedsReview 原文（不可把原文缺失标为复现），但警告与详情未分层；`Ok(false)` 被 `.err()` 吞掉、恢复/删备份共用通用确认、历史重扫与备份按钮互斥、25 条整页误判及 UTC、预览固定时间均可定位。
- 保留 GPUI 页长 25、Tauri 页长 20；两边统一多读 1 条并截掉探针。恢复、删除与重扫只读取已有 DTO 权限；现平台生产后端通常不会同时发备份和可重扫标记，组合项使用同一生产渲染路径喂入两项获准的 DTO，不代表在 Linux 获得 Windows 原生权限。
- Tauri 挂载回归：历史 7/7、卸载审阅 13/13；包括复制路径、剪贴板拒绝、无权限/损坏记录和保留二次确认。单工单冻结树 TypeScript 检查、生产及 Demo 构建通过。整套首次 1860 通过、3 个 App 用例未通过；其中 late backup snapshot 在未改动 7551b2b2 对照树也失败，另外两个在原树两 worker 定向复跑通过。随后 05 冻结树 `vitest run --maxWorkers=2` 完整复跑 171 文件、1863/1863 全绿，不跳过或放宽用例。
- Rust 接同一既有 Core 库执行实际 GPUI 预览构造测试：旧树 0/1（明确报固定时间），05 树 1/1；同一历史时间函数的直接 Rust 测试 2/2（含 EST5EDT 两日期实际地区偏移）。这三项未替代 GPUI 整壳构建和测试；后者仍待联合窗口。未触发原生 Windows 残留目录打开或 macOS 恢复。
- 02+05 冻结树 d86ea3541a：Tauri TypeScript、生产和 Demo 均成功；完整两 worker Vitest 172 文件、1868/1868，均退出 0。未将 Web 构建算作原生 Tauri/Linux WebView 测试。

- 最终集成验证：02、05、07 冻结树 `63eb9a8391137987ca65ba2d5f59deefc4309917`，重新编译、校验来源与测试二进制。Linux GPUI 454 通过，0 失败，3 原有手工忽略，仅按云端规则过滤 3 个 Unix socket。实际运行并通过卸载不确定/目录打不开、恢复与删备份不同文案、组合历史操作与末页、动态 UTC、本地夏令时等用例。没有把真实 Windows/macOS 文件操作列为通过。
- 实现与关联验证提交：`bf7bf285`。
