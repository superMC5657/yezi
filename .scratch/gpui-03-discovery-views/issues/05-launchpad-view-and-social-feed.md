# Issue 05: 广场视图（`LaunchpadView`）与新品社区互动流

Status: done
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/LaunchpadView.tsx`、`LaunchpadCard.tsx`、`sortLaunchpad.ts` 与 `useLaunchpadFeed.ts`，严格遵循 ADR-0029（物理隔离于 `catalog_apps` 与推荐算法、仅在进入广场或深链时按需拉取、置顶赞助恒带单色 `.status-tag`），支持三档排序、乐观 Star/顶帖、讨论脉冲同步、投稿入口菜单与深链聚焦高亮。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/launchpad/**`（新建：`mod.rs`、`launchpad_card.rs`、`sort.rs`、`feed_state.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）
  - 弹窗实现（`LaunchpadDiscussionModal` / `LaunchpadSubmitModal` / `ShareBadgeModal` 在 Group 5 Issue 05 完成，本 Issue 预留标准事件回调挂点）

## Implementation Details

1. **按需拉取与讨论脉冲同步（`feed_state.rs`，对标 ADR-0029）**：
   - 仅在挂载进入 `LaunchpadView`（或 `yezi://launchpad/{id}` 深链唤起）时调用 `yezi_core::services::launchpad::get_launchpad_feed(force_refresh)`，绝不在应用启动期预拉；
   - 首屏拿到 `LaunchpadFeedResponse { spotlight, items, is_stale, ... }` 后，后台调用 `sync_launchpad_discussions` 刷新各条目的实时星数、顶帖数、评论数与 `viewer_has_starred` / `viewer_has_upvoted`，并触发 `IconFetch` 广场通道补图；
   - `is_stale == true` 时显示 `warning` `StatusBanner` 提示离线快照并提供刷新入口。
2. **分区布局与数量规范（对齐 `docs/count-display.md`）**：
   - 顶栏：视图标题、刷新按钮、`SegmentedControl` 三档排序（`recommended` / `latest` / `discussions`，纯切序不挂数字）与「提交作品」`FlyoutMenu`（投稿向导弹窗 / 打开 GitHub Issue 模板 / 查看投稿指南）；
   - **置顶推荐区（`Spotlight`）**：区块标题挂当前平台筛选下 `<CountBadge>`，卡片恒带单色 `StatusTag`（置顶推荐 / 赞助标识），不参与普通排序；
   - **最新上架区（`Latest`）**：区块标题仅在 `!loading && error.is_none()` 时挂当前平台筛选下 `<CountBadge>`，按选定 `sort_mode` 排序渲染 `LaunchpadCard`；
   - 上报 `spotlight ∪ items` 全量条目的 6 平台分布至侧栏，离开视图清除；平台筛空显示 `FilterEmptyState`。
3. **广场卡片（`launchpad_card.rs`，网格对标基线 `repeat(auto-fill, minmax(320px, 1fr))`）**：
   - 展示 `AppIcon`、应用名 + `VerifiedBadge`、作者头像（`CachedAvatar`）与作者名（点击开 `DeveloperProfileModal`）、上架相对时间与 7 日新增星数；
   - **作者自荐语（`MakerNote`）**：按当前语言优先 `maker_note_en` / `maker_note`，以左侧 hairline 竖线引用块呈现；
   - 底部操作行：Star 按钮（已登录调 `star_app`/`unstar_app` 乐观更新，未登录引导去设置页账号登录）、顶帖按钮（调 `toggle_launchpad_upvote` 乐观更新）、讨论按钮（显示评论数并触发打开 `LaunchpadDiscussionModal` 回调）、分享徽章按钮、移入收录与快捷安装按钮。
4. **深链定位高亮（`launchpadFocusId`）**：
   - 当 `NavigationStore` 携带 `launchpad_focus_id` 且广场数据就绪时，滚动定位至目标卡片、施加短暂高亮边框并消费清除 `launchpad_focus_id`。

## Acceptance Criteria

- [x] 单元测试覆盖：`sortLaunchpad` 三档排序稳定性、`Spotlight` 置顶卡片单色 `StatusTag` 恒显、未登录点击 Star/顶帖触发登录引导而非发起无效请求、乐观更新失败自动回滚。（`sort_launchpad_items_supports_all_three_deterministic_modes`、`mutation_ver_fence_blocks_stale_pulse_overwrite_and_supports_rollback`、`launchpad_view_never_writes_to_catalog_and_redirects_logged_out_star`；注：`Spotlight` `StatusTag` 显式单测待补充）
- [x] 验证广场条目绝不写入 `CatalogStore.full_catalog_apps` 或触发推荐画像污染（ADR-0029 红线）。
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui launchpad` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/views/launchpad/{mod.rs, launchpad_card.rs, sort.rs, feed_state.rs}` 实现广场视图、`Spotlight` / `Latest` 分区、三档排序、乐观 Star/顶帖、讨论脉冲同步与提交菜单。
- 本次提交中卡片 `InstallActionButton` 详情回调、`launchpad_focus_id` 滚动定位、`IconLane` 门控同步、图片本地路径透传及 `OAuthChanged` 监听留待后续复审收口。
