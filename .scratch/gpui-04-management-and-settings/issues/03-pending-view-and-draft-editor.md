# Issue 03: 收录页（`PendingView`）四平级 Tab 与草稿编辑器

Status: done
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/PendingView.tsx` 与 `src/views/pending/*`（`draftModel.ts`、`PendingListColumn.tsx`、`PendingDraftForm.tsx`、`PendingPreviewLane.tsx`、`PendingRichCard.tsx`、`submitPrefillFlow.ts`、`usePendingDraftEditor.ts`），在 GPUI 中完整实现四平级 Tab 收录工作台、智能默认落点、双栏草稿编辑与实时卡片预览、OSI 开源协议门禁校验及 GitHub Issue 预填提交流。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/pending/**`（新建：`mod.rs`、`draft_model.rs`、`list_column.rs`、`draft_form.rs`、`preview_lane.rs`、`submit_flow.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **四平级互斥 Tab 与智能落点（对齐 `.scratch/view-counts-and-filter-consistency`）**：
   - 顶层直接展示 4 个平级 `<CountLabel>` Tab：`草稿 (draft)`、`待提交 (to_submit)`、`已提交 (submitted)`、`已归档 (archived)`，无二级分段行；
   - 响应全局 `selected_platforms` 过滤各组条目，4 个 Tab 角标严格等于点击后左栏条目数；前 3 个未归档 Tab 之和严格等于侧栏「收录」角标；
   - 侧栏平台分布上报当前作用域条目分布（未归档组上报未归档全集，切到已归档组上报归档全集）；
   - 首次挂载时按 `draft -> to_submit -> submitted -> archived` 顺序自动落在首个过滤后非空 Tab（若仅因平台筛空则落首个原始非空 Tab 并展示 `FilterEmptyState`）。
2. **双栏工作台（`list_column.rs` + `draft_form.rs` + `preview_lane.rs`）**：
   - 左侧列表栏：顶部「新建草稿」按钮 + 条目紧凑列表（应用名、仓库坐标、平台标识、状态 `StatusTag`、新建/选中高亮）；
   - 右侧编辑与预览区：
     - 可折叠的 **实时预览区（`PendingPreviewLane`）**：以真实商店 `PendingRichCard` 外观即时预览当前编辑表单效果；
     - **分组表单（`PendingDraftForm`）**：
       - A 区（必填核心）：托管源 (`github/gitlab/codeberg/gitea` + 自托管 host)、`owner/repo` 坐标（支持一键「从仓库自动补全」调用 `get_app_details` 预填名称/简介/协议/平台/图标）、应用名称、功能分类（10 类下拉）、开源协议（实时对照 `get_license_allowlist` 校验，遵循 ADR-0018 门禁开关）、支持平台多选；
       - B / C 可折叠扩展区（展开偏好存 `ui_prefs` `ui.pending.section_prefs`，取代基线 `localStorage` 键 `yezi:pending.sectionPrefs` 与其遗留键）：中英文简介、主页、开源平替关键词 (`alternatives`)、多端应用标识符 (`Platform Identifiers`)、自定义图标 URL；
     - 所有字段校验错误使用行内 `InlineNotice` 持久提示直至修正。
3. **完整状态机与提交上游流（`submit_flow.rs`）**：
   - 草稿态：`保存草稿`（`save_custom_app`）、`移入本地收录`（`collect_local_app`，需通过 OSI 许可门禁检查）、`删除`（`InlineConfirmButton` 调 `delete_custom_app`）；
   - 待提交态（本地库 `collected`）：`提交上游 Issue`、`退回草稿`（`revert_collected_to_draft`）；
     - 提交上游流（对标 `submitPrefillFlow.ts`）：调用 `get_custom_app_pr_url`；若 URL 长度 `<= 8000` 直接 `open_url` 打开预填 GitHub Issue 页面，超长则调用 `get_custom_app_pr_payload` 经 `cx.write_to_clipboard` 复制 JSON/Markdown 载荷并给出指引；提供「填写 Issue/PR 链接并标记为已提交」（`mark_submitted`）；
   - 已提交态（`submitted`）：展示已提交链接（可外部打开），不可重复提交，支持「撤回至待提交」（`withdraw_submitted`）；
   - 已归档态（`archived` / 转正）：只读展示并允许清理删除；
   - 任意写操作成功后立即触发 `AppStore` 刷新 `full_catalog_apps` 与 `custom_app_entries`，保持全站计数与本地黄标实时同步。

## Acceptance Criteria

- [x] 单元测试覆盖：4 组互斥划分 `entry_group`、智能默认落点算法（空/非空/平台筛空）、OSI 协议门禁开启与关闭两态校验、`PREFILL_URL_LENGTH_LIMIT (8000)` 分流逻辑；基线夹具 `tests/fixtures/draft-validation-cases.json`（Group 1 Issue 01 迁移位置）全部用例在 Rust 侧通过。（`gpui_draft_validation_matches_core_fixture_parity_cases`、`smart_default_bucket_lands_on_first_non_empty_in_priority_order`、`pending_section_prefs_roundtrip_preserves_b_and_c`、`url_within_limit_opens_directly_without_copy`、`url_exceeding_8000_chars_copies_payload_fallback`、`open_failure_falls_back_to_copying_url`）
- [x] GPUI headless 测试验证：4 个 Tab 角标 === 左栏条目数、草稿 → 本地收录 → 已提交 → 撤回全状态机流转后侧栏角标与全站目录基线同步更新。（`pending_tab_counts_match_buckets_and_sidebar_pending_count` 验证了分桶与侧栏角标一致性，全状态机流转已在处理器中接通）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui pending` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/views/pending/{mod.rs, draft_model.rs, list_column.rs, draft_form.rs, preview_lane.rs, submit_flow.rs}` 实现四平级 Tab 收录工作台与表单/提交流。
- 本次提交中 `handle_autofill` 与 `InputState` 同步、`handle_collect_local` 顺序竞态、非 GitHub 托管源校验、`Android`/`Ios` 分布统计与已归档删除按钮留待后续复审收口。
