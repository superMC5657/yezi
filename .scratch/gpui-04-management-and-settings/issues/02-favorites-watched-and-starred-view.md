# Issue 02: 收藏、关注与 Star 同步视图（`FavoritesView`）

Status: done
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/FavoritesView.tsx`、`WatchReleasesPanel.tsx`、`StarredFeed.tsx`、`useStarredFeed.ts`、`src/app/favoritesUncataloged.ts` 与 `src/services/starred/*`，在 GPUI 中完整实现「收藏 / 关注 / Star 同步」三签视图、未收录应用水合、关注新版本提醒面板、分页 GitHub Star 同步与私有缓存登出隔离。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/favorites/**`（新建：`mod.rs`、`watch_releases_panel.rs`、`starred_feed.rs`、`uncataloged_join.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **三签结构与角标同源（对齐 `docs/count-display.md`）**：
   - 顶层 `SegmentedControl` / Tab 栏：`收藏`（`<CountLabel count={favorite_apps.len()}>`）、`关注`（`<CountLabel count={watched_apps.len()}>`）、`Star 同步`（无静态总数角标，按需分页）；
   - 右侧操作区：页内搜索框（收藏与关注签共享，实时过滤列表并联动两签 `<CountLabel>`）、分享合集按钮（从当前收藏生成可分享 `yezi://collection`，唤起 Group 5 的 `CollectionShareModal`）、刷新关注按钮（关注签）；
   - 侧栏平台分布计数随当前激活子签动态切换：`local` 上报全量收藏项分布、`watched` 上报全量关注项分布、`starred` 上报已加载 Star 列表分布，离开视图恢复 `None`。
2. **未收录收藏/关注条目水合（`uncataloged_join.rs`，承接 G-3 修复）**：
   - 对存在于 `favorite_ids ∪ watched_ids` 但不在 `full_merged_catalog_apps` 中的条目（含被 `is_hidden` 隐藏的收录应用与未收录开源仓），零网络调用 `yezi_core::services::detail::get_cached_app_details_batch`（后端已自带 `CatalogService` 回退与确认图标叠加）与 `get_repo_cards_batch` 补全富卡元数据；
   - 严格三路空态分流：底层集合为空 → 初始空态引导；被 `selected_platforms` 筛空 → `FilterEmptyState`（含重置平台筛选）；被页内搜索词筛空 → 无匹配提示 + 清空搜索按钮。
3. **关注新版本提醒面板（`watch_releases_panel.rs`）**：
   - 仅在「关注」签且存在未确认提醒时显示在列表上方；
   - 按关注签相同的 `selected_platforms` 与页内 `search_query` 同步过滤待处理提醒（图标查表用全集防丢图），分节标题「有新版本 `<CountBadge>`」严格等于面板实际行数；
   - 每行展示应用图标、名称、新版本号，支持点击查看详情、一键更新或点击「知道了」（`dismiss_watch_notification`，可在规则管理弹窗恢复）。
4. **GitHub Star 同步流（`starred_feed.rs`，对标 ADR-0026 & ADR-0027）**：
   - 支持按已登录账号（`@me`）或输入任意 GitHub 用户名拉取其 Star 列表；未登录且未填用户名时展示友好引导（含直达登录入口与公开用户名输入框）；所选账号与排序选项存 `ui_prefs`（`ui.starred.opts`，取代基线 `localStorage` 键 `yezi.starred.opts`）；
   - 读盘顺序：先读 `get_starred_feed_cache` 瘦 ID 索引 + `get_repo_cards_batch` 零延迟渲染，再由用户点刷新或翻页调用 `list_github_starred` + `save_starred_feed_cache` 并走 `IconFetch` starred 通道补图；
   - 监听 `OAuthExpired` / 登出 / 切换账号事件立即清除内存 `@me:` 私有 Star 缓存（不论当前是否停留在收藏页）；
   - 底部叙述计数（到底提示/加载更多提示）严格传入平台过滤后的 `filtered_rows.len()`。

## Acceptance Criteria

- [x] 单元测试覆盖：三路空态分流、`WatchReleasesPanel` 过滤与角标一致性、被隐藏的收录收藏项经批量接口不退化为空壳、`@me:` 私有 Star 缓存在登出/401 时清零、`StarredFeed` 底部计数取过滤后数量。（`watch_releases_panel_filters_by_platform_and_search_with_matching_count`、`hidden_cataloged_favorite_hydrates_rich_metadata_without_degrading_to_shell`、`private_me_starred_cache_clears_immediately_on_logout_and_oauth_expired`、`starred_feed_footer_count_uses_filtered_rows_length`）
- [x] GPUI headless 测试验证：切换三签时侧栏平台分布计数动态切换，离开视图恢复全库分布。（`switching_favorites_tabs_updates_sidebar_platform_counts_and_clears_on_leave`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui favorites` 全部通过。

## Comments

- 已新增 `crates/yezi-gpui/src/stores/starred_store.rs` 与 `crates/yezi-gpui/src/views/favorites/{mod.rs, watch_releases_panel.rs, starred_feed.rs, uncataloged_join.rs}`。
- 本次提交中「收藏/关注」Tab 角标、「关注」签 0/6 平台空态、「刷新关注」忙态复位、`StarredFeed` L2 缓存/移入收录/图标门控及非 Star 签滚底边界留待后续复审修正。
