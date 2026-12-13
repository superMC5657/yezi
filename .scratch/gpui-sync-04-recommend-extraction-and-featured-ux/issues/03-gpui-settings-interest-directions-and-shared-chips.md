# Issue 03: `yezi-gpui` 共享 `InterestChips` 与设置页重选/清空兴趣方向

Status: resolved
Blocked by: —

## Summary

对齐 `main` 提交 `7616add3`：在 `yezi-gpui` 抽取共享的 10 分类多选胶囊组件 `InterestChips`（供精选页冷启动 `InterestPicker` 与设置页共用），并在设置页「用户画像」（`AffinityPrivacySection`）中新增「感兴趣的方向」子行，支持随时选择、重新选择、保存/取消或一键清空兴趣方向，同步更新双语 i18n 文案与设置页搜索关键词。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/components/interest_chips.rs`（新建）
  - `crates/yezi-gpui/src/components/mod.rs`
  - `crates/yezi-gpui/src/views/featured/interest_picker.rs`
  - `crates/yezi-gpui/src/views/settings/affinity_privacy.rs`
  - `crates/yezi-gpui/locales/zh-CN.json`
  - `crates/yezi-gpui/locales/en-US.json`
- Do not modify:
  - `crates/yezi-core/**`（`SocialFacade::save_interest_seeds` 已支持传入空数组清空及非空数组覆写）

## Implementation Details

1. **参考基线**：对标 `git show 7616add3 -- src/components/{InterestChips.tsx,AffinityInterestsRow.tsx,AffinityPrivacyRow.tsx} src/views/FeaturedView/InterestPicker.tsx src/views/SettingsView.tsx src/locales/{zh-CN,en-US}.json`。
2. **共享胶囊组件（`components/interest_chips.rs`）**：
   - 提供纯辅助函数 `toggle_category(prev: &BTreeSet<String>, cat: &str)` 与 `ordered_categories(selected: &BTreeSet<String>) -> Vec<String>`（严格按 `yezi_core::db::custom_apps::OFFICIAL_CATEGORIES` 顺序导出）。
   - 提供 `InterestChips` 渲染组件：渲染 10 个标准分类多选胶囊，选中态带 `YeziIcon::Check` 单色勾选图标并遵循 Linear D4 palette token（禁止硬编码字面量色值），支持 `disabled` 态与可自定义 `id_prefix`。
   - 重构 `views/featured/interest_picker.rs` 复用 `InterestChips` 与辅助函数，消除分类选择重复代码。
3. **设置页「感兴趣的方向」子行（`views/settings/affinity_privacy.rs`）**：
   - 在双信号源开关下方、统计摘要上方新增「感兴趣的方向」子行（带 `YeziIcon::Compass` 或等价单色语义图标与标题 `affinity_privacy.interests_title`）：
     - 非编辑态：若已有 `interest_seeds`，显示「清空」（`clear_interests_btn`）与「重新选择」（`reselect_interests_btn`）；若为空，仅显示「选择方向」（`select_interests_btn`）。
     - 编辑态：展开内联 `InterestChips`（初始回填归一化后的当前 `interest_seeds`），底部提供「保存」（`common.save`，无变更 `dirty == false` 或 `busy` 时禁用）与「取消」（`common.cancel`）。
   - 保存/清空均经 `core.social().save_interest_seeds(categories)` 落库，复用互斥 `busy` 状态防并发重入，成功后重载摘要、广播 `AppEvent::AffinityUpdated`（驱动精选页刷新）并通过本节 `FeedbackState` 显示 `interests_saved` 或 `interests_cleared` 原地提示（失败显示 `action_failed`，遵循 `docs/notifications.md` 形态 C，不弹全局 Toast）。
   - 扩充 `matches_affinity_search`，纳入 `affinity_privacy.interests_title` 与「方向 / 重新选择 / directions / reselect」等中英文关键词。
4. **双语 i18n 同步（`crates/yezi-gpui/locales/{zh-CN,en-US}.json`）**：
   - 新增键：
     - `affinity_privacy.interests_title`（`感兴趣的方向` / `Interest directions`）
     - `affinity_privacy.select_interests_btn`（`选择方向` / `Choose directions`）
     - `affinity_privacy.reselect_interests_btn`（`重新选择` / `Change`）
     - `affinity_privacy.clear_interests_btn`（`清空` / `Clear`）
     - `affinity_privacy.interests_saved`（`已更新兴趣方向` / `Interest directions updated`）
     - `affinity_privacy.interests_cleared`（`已清空兴趣方向` / `Interest directions cleared`）
   - 更新 `featured.interest.desc`：
     - `zh-CN`：`只保存在本机，用来挑选首页推荐，随时可在设置中修改或清除。`
     - `en-US`：`Stored only on your device to pick Home recommendations. You can change or clear them anytime in Settings.`
   - 注意遵循 `docs/count-display.md` 与 `i18n.rs` 守卫测试（键双语精确对齐、无括号计数文案）。

## Acceptance Criteria

- [x] `InterestChips` 被 `FeaturedView::InterestPicker` 与 `AffinityPrivacySection` 共同复用；
- [x] 设置页「用户画像」支持选择、重选、脏检查保存、取消及一键清空兴趣方向，保存/清空后同步落库并触发 `AppEvent::AffinityUpdated`；
- [x] `i18n::tests::locales_parse_and_have_exact_key_parity`、`source_i18n_keys_exist_in_both_locales`、`theme::tests::static_guard_forbids_hardcoded_literal_colors_outside_palette_and_language_table` 以及新增的 `affinity_privacy` 单元测试全部通过；
- [x] `cargo test -p yezi-gpui` 与 `cargo clippy -p yezi-gpui --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `2179bfa`, `b16ee1f`.
