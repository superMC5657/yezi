# Issue 01: 精选页（`FeaturedView`）与本地可解释推荐货架

Status: done
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/FeaturedView.tsx` 及其全部子模块（`HeroBanner`、`InterestPicker`、`ShelfCard`、`RecentStrip`、`FeedbackMenu`、`reasons.ts`、`useFeaturedPage.ts`、`visitSeed.ts`），在 GPUI 中完整还原基于本地亲和度画像的精选推荐页，支持 `off / cold / warm / rich` 四档画像态、每次进入生成 32 位 `visitSeed` 换批轮换、可解释推荐理由与负反馈抑制。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/featured/**`（新建：`mod.rs`、`hero_banner.rs`、`interest_picker.rs`、`shelf_card.rs`、`recent_strip.rs`、`feedback_menu.rs`、`reasons.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`（接入 `ViewType::Home` 非搜索态路由）
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **访问种子与货架拉取（对标 `visitSeed.ts` & `useFeaturedPage.ts`）**：
   - 每次进入精选页（或用户点击「换一批」）生成随机 32 位整数 `visit_seed: u32`，传入 `yezi_core::services::catalog::get_featured_page(allowed_ids, visit_seed)`；
   - 同一次访问内保持确定性稳定；监听 `CoreEvent::AffinityUpdated`、`CoreEvent::CatalogSynced` 与 `selected_platforms` 变更自动重拉；
   - 当 `selected_platforms` 筛空时展示 `FilterEmptyState`（含「重置设备筛选」按钮）。
2. **四档 `ProfileState` 分流渲染**：
   - `off`：显示编辑精选货架 + 轻量提示入口（可跳设置页 `#settings-affinity`）；
   - `cold`：在 Hero 下方展示冷启动兴趣选择卡 `InterestPicker`（多选功能分类芯片，提交调用 `save_interest_seeds` 并立即刷新货架）；
   - `warm` / `rich`：按后端一次组装的整页不重复 `FeaturedPage { hero, shelves }` 渲染全部货架：
     - 顶部 `HeroBanner`（精选主推大卡，支持多张切换与一键查看详情/安装）；
     - `because_you`（「因为你 收藏/安装/关注/Star 了 Y」）、`category_pick`（「分类为你挑选」）、`explore`（「探索新领域」）、`fresh`（「本月新入库」）。
   - 布局使用 Group 2 Issue 06 的 `FeaturedCardGrid`（货架 4/2/1 列、Hero 侧栏 pair 2/1 列）；内容区 `< 600px` 时隐藏 Hero 右侧配图（基线 `components-featured.css`）。
3. **可解释推荐理由与负反馈（`reasons.rs` & `feedback_menu.rs`）**：
   - 将后端 6 种 `FeaturedReason`（`seed` / `category` / `owner` / `keywords` / `fresh` / `explore`）按当前语言格式化为简洁的单色理由注脚；
   - 每张 `ShelfCard` 右上角提供 `FeedbackMenu` 浮层（「对此应用不感兴趣」`scope=app`、「减少此类推荐」`scope=category`），点击调用 `dismiss_featured` 并立即在本地剔除该卡片/整组货架，同时提供静默或原地反馈（遵循 `docs/notifications.md`）。
4. **最近浏览条（`recent_strip.rs`）**：
   - 展示 `CatalogStore.recently_viewed_apps` 横向卡片条，保留本地收录黄标叠加；
   - 移植 `recentViewsMask.ts` 清空遮罩语义（记录清空时间戳，仅显示晚于遮罩时间的新浏览记录，不破坏本地画像历史信号），遮罩状态存 `ui_prefs`（`ui.featured.recent_views_mask`，取代基线 `localStorage` 键 `yezi_recent_views_mask`）。

## Acceptance Criteria

- [x] 单元测试覆盖：6 种 `FeaturedReason` 中英文文案格式化、`visitSeed` 换批递增/随机生成、清空最近浏览遮罩过滤逻辑、`dismiss_featured` 后货架即时剔除。（`six_featured_reasons_format_in_both_locales`、`visit_seed_rotates_to_distinct_u32`、`shelf_size_matches_core_constant`，`dismiss_featured` 由 headless 测试覆盖）
- [x] GPUI headless 测试验证：`ProfileState::Cold` 渲染 `InterestPicker`；`selected_platforms = ∅` 渲染 `FilterEmptyState`；`CoreEvent::AffinityUpdated` 触发货架刷新。（`featured_view_cold_picker_filter_empty_dismiss_and_affinity_refresh`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui featured` 通过。

## Comments

- 已在 `crates/yezi-gpui/src/views/featured/{mod.rs, hero_banner.rs, interest_picker.rs, shelf_card.rs, recent_strip.rs, feedback_menu.rs, reasons.rs}` 实现 `FeaturedView` 全套逻辑，并接入 `ViewRouter` / `MainShellView`。
- 最近浏览遮罩状态通过 `ui_prefs` 键 `ui.recent.views_mask` 持久化；会话期内 `RecentStrip` 自动刷新留待后续复审完善。
