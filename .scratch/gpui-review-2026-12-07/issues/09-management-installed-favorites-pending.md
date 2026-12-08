# Issue 09: Management — `InstalledView`, `FavoritesView` & `PendingView` Fixes

Status: resolved
Batch: Batch 5 (Management Views)
Severity: Critical (S-08, S-10, S-11, S-12, S-13, S-20, G4-a1..a4, G4-b1, G4-c1..c7, G4-c10, G4-c11)
Exclusive Files:
- `crates/yezi-gpui/src/views/installed/mod.rs`
- `crates/yezi-gpui/src/views/installed/manage_model.rs`
- `crates/yezi-gpui/src/views/installed/download_task_row.rs`
- `crates/yezi-gpui/src/views/installed/changelog_drawer.rs`
- `crates/yezi-gpui/src/views/installed/inline_version_editor.rs`
- `crates/yezi-gpui/src/views/favorites/mod.rs`
- `crates/yezi-gpui/src/views/favorites/starred_feed.rs`
- `crates/yezi-gpui/src/views/pending/mod.rs`
- `crates/yezi-gpui/src/views/pending/draft_form.rs`
- `crates/yezi-gpui/src/views/pending/draft_model.rs`
- `crates/yezi-gpui/src/views/pending/list_column.rs`
- `crates/yezi-gpui/src/views/pending/preview_lane.rs`

## Findings

1. **[CRITICAL] `FavoritesView` 多项核心缺陷 & `StarredFeed` 缺口**（S-11, S-12, G4-a3, G4-b1, G4-c2, G4-c3, G4-c4, G4-c10, G4-c11）
   - `favorites/mod.rs:389-393`：「收藏」「关注」Tab 角标显示未筛选总数，且给 `Star 同步` Tab 违规范挂角标。
   - `favorites/mod.rs:404, 417-460, 522-538`：「关注」签 0/6 全不选时渲染完全空白；「收藏」签 0/6 且池空时误渲染 `EmptyState`；`ResetPlatformFilter` 清 `search_query` 未清 `InputState`。
   - `favorites/mod.rs:175-178, 357, 627-633`：「刷新关注」按钮点击一次后永久锁死禁用（仅在 `CatalogSynced` 复位，而 `refresh_watched_updates` 永不发该事件）。
   - `favorites/mod.rs:193, 579-613`：有提醒时不自动落「关注」签，且「关注」签缺合集分享按钮。
   - `starred_feed.rs:126-128, 219-261, 367-390, 494-510, 742-754, 894-933`：在「收藏」「关注」签滚到底偷跑在线分页（违背 ADR-0019）；缺少 `on_move_in`、冷启动读 L2 SQLite、`IconStore` `starred` 门控、「一键收藏已收录」工具栏；L2 恢复 `max_page` 循环计算错判 `has_more`。
2. **[CRITICAL] `PendingView` / `PendingDraftForm` 自动补全、竞态、非 GitHub 源及平台计数崩溃/缺失**（S-08, S-10, S-13, G4-a4, G4-c5, G4-c6, G4-c7, G4-c10）
   - `draft_form.rs:373-434, 266-315`：`handle_autofill` 不更新 `InputState`，导致不可见且保存瞬间被覆写清空。
   - `draft_form.rs:483-486`：`handle_collect_local` 并发竞态派发 `save_custom_app` 与 `collect_local_app`。
   - `draft_model.rs:165-168`、`draft_form.rs:210-216`：非 GitHub 托管源（Codeberg / Gitea / GitLab）草稿永远 `id_mismatch` 失败，且 `load_item` 重置托管源为 `GitHub`。
   - `draft_model.rs:245-252, 307-325`：`compute_pending_platform_counts` 与 `partition_pending_entries` 作用域错误且漏算 `Android` / `Ios`。
   - `pending/mod.rs:80, 128-132, 198, 426-434, 440-523, 538-556, 586-601`：已归档缺「删除」按钮、0/6 空态错误、`initial_bucket_picked` 过早锁定、删除/迁移后 `selected_id` 悬空、`is_new_draft_mode` 卡死、乐观成功提示被事件擦除。
   - `draft_form.rs:50-123, 552, 846-907, 952, 963`：漏渲染 `publishers`/`category_name`、`identifiers` 误用单行输入、缺脏态保护、硬编码 `"SPDX OK"`/`"install_dirs"`/`"search_subdirs"`；`list_column.rs:76-111` 左栏无平台标识；`preview_lane.rs:13, 39` 直接用 `gpui_component::IconName` 绕过 `YeziIcon`。
   - `pending/mod.rs:50, 217-220, 270, 426-434` & `pending/draft_form.rs:42, 416-419, 455-458, 487-490`（S-20）：`Success`/`Info` 行内反馈未接入 `FeedbackState` 自动消失。
3. **`InstalledView` 筛选签、下载任务行与变更日志抽屉缺陷**（S-12, G4-a1, G4-a2, G4-c10, G4-c11）
   - `installed/manage_model.rs:8-15`、`installed/mod.rs:143-173, 358, 424-502`：核对 `Hidden`（已隐藏）vs `Downloads` 签及其平台分布上报；修复离页未清 `last_reported_counts`；0/6 平台空态正确渲染 `FilterEmptyState`；`ViewFocus::Updates` 清空 `InputState`。
   - `download_task_row.rs:37-91` 补齐 SHA-256「校验中」阶段态；`changelog_drawer.rs:31-41, 99-109` 改用可滚动完整 Markdown 渲染；`inline_version_editor.rs:48-57` 响应 `Esc` 退出。

## Acceptance Criteria

- [x] `FavoritesView`：Tab 角标传可见过滤数量、移除 `Star 同步` 角标、修复 0/6 空白与 `InputState` 重置、正确复位 `refreshing_watched`、有提醒自动落「关注」签并配合集分享；`StarredFeed` 补齐 `on_move_in`/L2/门控/一键收藏并禁止在收藏/关注签触发在线分页。
- [x] `PendingView`：`handle_autofill` 同步刷新 17 个 `InputState`；`handle_collect_local` 串行化保存与纳管；非 GitHub 源校验与 `load_item` 正常保留源站；平台统计覆盖当前 Tab 全 6 平台；补齐归档删除、`publishers`/`category_name`/多行 `identifiers`/脏态保护/本地化文案/`YeziIcon` 替换，并将 `pending/mod.rs` 与 `pending/draft_form.rs` 行内 `Success`/`Info` 反馈接入 `FeedbackState` 自动消失。
- [x] `InstalledView`：修复离页 `last_reported_counts`、0/6 `FilterEmptyState`、`ViewFocus::Updates` `InputState` 清空、`Hidden` 签与隐藏计数、校验中阶段、`ChangelogDrawer` 滚动 Markdown 与 `Esc` 取消。
- [x] 补齐相关视图无头/状态机回归测试，`cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 实现：`FavoritesView` 角标改传可见数、移除 Star 同步角标、`resolve_pool_empty_kind` 统一 0/6 优先空态、`ResetPlatformFilter` 同步清 `InputState`、刷新按钮改读 store `is_refreshing_watched`（去掉永久锁死的本地标志）、有提醒且未手动选签时自动落「关注」签、「关注」签补合集分享；`StarredFeed` 仅在「Star 同步」签前台响应滚底续拉、冷启动无 L1 时零网络读 L2、L2 `max_page` 预先求得、Starred 图标通道水位门控、卡片 `on_move_in`、「收藏已加载的已收录应用」工具栏。
- `PendingView`/`PendingDraftForm`：行内反馈全部接入 `FeedbackState`；自动补全回写全部 17 个输入框；「收录进本地」改为先落盘成功再纳管；`load_item` 从 id 还原托管源/宿主；归档签补二次确认删除；0/6 走平台重置空态；初始分组待收录池加载后再锁定；悬空选中回落首项、迁移项跟随新分组、新草稿保存后退出新建模式；脏态拦截（首次切换仅提示）；补 `category_name`/`publishers` 输入、`identifiers` 改多行 `Textarea`、协议/目录文案本地化；左栏平台图标；预览栏改用 `YeziIcon`；平台统计按当前签覆盖 6 平台。
- 偏差说明：core `validate_custom_item` 与 `draft-validation-cases.json` 契约明确拒收非 GitHub 草稿 id，GPUI 侧保持契约一致，改为专用 `pending.errors.forge_unsupported` 提示（不再误报 `id_mismatch`），表单回显源站；放开非 GitHub 收录需先改 core。
- `InstalledView`：新增「已隐藏」签（存在隐藏项时出现，可取消隐藏）与按签平台分布上报、离页复位 `last_reported_counts`、0/6 恒渲染 `FilterEmptyState`、`ViewFocus::Updates` 清空搜索 `InputState`；下载行字节落齐未出结论时显示「SHA-256 校验中」；更新日志改为可滚动 `MarkdownView`；行内版本编辑支持 `Esc` 退出。
- 本地化：`pending.*`、`installed.*` 段尾追加文案。实测：`cargo check -p yezi-gpui` 通过；`cargo test -p yezi-gpui --bin yezi -- views::installed views::favorites views::pending` 28 项全过，`i18n`/`components` 守卫 35 项全过。
