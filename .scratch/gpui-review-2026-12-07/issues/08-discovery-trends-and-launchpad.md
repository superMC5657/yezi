# Issue 08: Discovery — `TrendsView` & `LaunchpadView` Parity, Icon Gates & Cards

Status: resolved
Batch: Batch 4 (Discovery Views)
Severity: High (S-09, S-12, S-14, G3-a1, G3-a2, G3-a3, G3-a5, G3-a6, G3-c2, G3-c3, G3-c4, G3-c5, G3-c6, G3-c7, G3-c8, G3-c9, G3-c14)
（注：若需为 `TrendsView` 裸行/横幅补齐少量缺失 i18n 键，对 `locales/{zh-CN,en-US}.json` 仅做尾部追加并与 `07`/`09`/`10`/`11`/`12` 错开写入。）
Exclusive Files:
- `crates/yezi-gpui/src/views/trends/mod.rs`
- `crates/yezi-gpui/src/views/trends/trend_card.rs`
- `crates/yezi-gpui/src/views/trends/trend_session.rs`
- `crates/yezi-gpui/src/views/launchpad/mod.rs`
- `crates/yezi-gpui/src/views/launchpad/launchpad_card.rs`
- `crates/yezi-gpui/src/views/launchpad/feed_state.rs`

## Findings

1. **`TrendsView` 与 `LaunchpadView` 图标门控绑定本地 UI 计数，与 `yezi-core` `IconLane` 原子计数漂移，导致流式图标全被拒收**（G3-c2）
   - `views/trends/mod.rs:152-160, 182-183, 316-318`、`views/launchpad/mod.rs:101-107, 119-120` vs `stores/icon_store.rs:524-531, 547-552`。
2. **`TrendsView` & `LaunchpadView` `FilterEmptyState::new` 位置参数错位 & 空池行为错误**（S-12, G3-c7）
   - `views/trends/mod.rs:667-676`、`views/launchpad/mod.rs:676-685`：传入 `(t(title), t(desc), t(reset_label), cb)`，导致本地化标题被当作 `ElementId`、描述被当主标题、正文缺失，且仅在 `unfiltered > 0` 时渲染。
3. **`lazy_backfill_platforms` 结果丢弃 & 离页清理死代码**（G3-c5, G3-c6）
   - `views/trends/mod.rs:101-104, 192, 377-379, 414-442, 546`、`views/launchpad/mod.rs:76-79, 185-187, 378-416, 516`（配合 `06` 在 `AppStore` 侧打通的平台回填通知/回传契约）。
4. **`LaunchpadView` / `LaunchpadCard` 多处核心交互与视觉缺陷**（S-09, S-14, G3-a1, G3-a2, G3-a5, G3-c3, G3-c8, G3-c14）
   - `launchpad_card.rs:655-680`：`InstallActionButton` 漏接 `.on_open_detail(...)`，Detail/Managed 无响应并吞点击。
   - `launchpad_card.rs:234-238` 漏传 `entry.summary.core.icon`，且 `launchpad/mod.rs:188-200` `queue_assembled_row_icons` 跳过本地路径。
   - `launchpad_card.rs:314-319` tooltip 文案直接拼成可见文本；`L259-264` 缺本地收录黄标；`feed_state.rs:96-119` 同步脉冲丢弃 `discussion_node_id`；`launchpad/mod.rs:76-79` 未订阅 `AppEvent::OAuthChanged`。
   - `launchpad/mod.rs:766` Spotlight 未按 `!loading && error.is_none()` 门控 `CountBadge`；`L630-633` 离线快照 `stale` 横幅缺「刷新/重新获取」按钮；`L203-236` 深链 `launchpad_focus_id` 只高亮不滚动定位；`L769-770` 网格应为 `minmax(320px, 1fr)` 自适应列宽而非固定 4 列。
5. **`TrendsView` 缺失规格项、裸行按钮与硬编码字号**（S-09, G3-a1, G3-a3, G3-c4, G3-c9）
   - `views/trends/mod.rs:459-506, 577-593, 621-624, 680-690`：缺少标题 `<CountBadge>`、分类筛选 UI、`AppRowList` 虚拟化与 `stale` 横幅刷新按钮。
   - `trend_card.rs:150-160`、`trend_session.rs:272`：富化后 `AppCard` 漏接 `.on_move_in(...)` 且未做 `annotate_is_cataloged`。
   - `trend_card.rs:244-454`：裸行缺少打开详情/作者主页/收藏按钮，且 `L376-383` 渲染不存在的 i18n 键 `"app_card.watch_active"` / `"app_card.watch_inactive"`（合法键为 `"app.watch_*"`）。
   - `trends/mod.rs:588, 596`、`trend_card.rs`（7 处）、`launchpad/mod.rs`（4 处）、`launchpad_card.rs`（9 处）硬编码 `px(...)` 字号绕过 `theme.typography`。
6. **无头测试缺口**（G3-a6）
   - 缺失 `VisualTestContext` 渲染 `TrendsView`/`LaunchpadView`、旧 `board_gen` 丢弃、4 种错误横幅及 Spotlight `StatusTag` 测试。

## Acceptance Criteria

- [x] `TrendsView` 与 `LaunchpadView` 图标门控对齐 `IconStore` / `IconLane` 实际世代计数；补齐离页清理与 `lazy_backfill_platforms` 状态回写。
- [x] 修正 `FilterEmptyState::new(id, title, reset_label, on_reset)` 参数顺序并正确覆盖 0/6 平台空态。
- [x] `LaunchpadCard` 补齐 `on_open_detail`、`core.icon`、本地收录标、tooltip 修正、自适应列宽、`discussion_node_id` 保留、`OAuthChanged` 订阅、Spotlight `CountBadge` 门控、深链滚动定位与 `stale` 刷新按钮。
- [x] `TrendsView` 补齐标题 `<CountBadge>`、分类筛选、虚拟化列表、`stale` 刷新按钮、裸行操作按钮、`on_move_in` + `annotate_is_cataloged` 与合法 `"app.watch_*"` 键。
- [x] 消除两视图所有硬编码像素字号，全部走 `theme.typography`；补齐 `VisualTestContext` 渲染及回归测试。
- [x] `cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 实现：两视图图标门控改为请求开始时推进水位并放开期望世代，core 返回后绑定 `IconLane::{Trend,Launchpad}::current()` 实际世代；离页清理挪到 store 观察回调（`sync_route`），删除 `render` 内的死分支；平台回填改用 `lazy_backfill_platforms_then`，结果写回 `enriched_by_id` / Feed 副本。
- `FilterEmptyState::new(id, title, reset_label, cb)` 参数顺序修正（描述走 `.description`），0 平台优先渲染筛空态；全平台无结果走 `EmptyState`。
- `TrendsView`：标题 `CountBadge`（数据落定门控）、分类筛选菜单（`OFFICIAL_CATEGORIES` 持久化到 `ui.trends.opts`）、`AppRowList` 虚拟化、`stale` 横幅刷新按钮；行统一用 `AppCard` 紧凑行（`annotate_is_cataloged` + `on_move_in`，名次/涨星走 `trend_gain_text`），未充实条目降级为未收录摘要并复用详情/作者/收藏/关注/收录按钮，去掉无效的 `app_card.watch_*` 键。
- `LaunchpadCard`：`on_open_detail`、`core.icon`/`icon_bg`、本地收录黄标、作者 tooltip 改为真实 Tooltip；`feed_state` 脉冲保留 `discussion_node_id`；订阅 `OAuthChanged` 强刷；Spotlight/最新 `CountBadge` 门控；深链高亮卡片经 `ViewShell::scroll_to_anchor_after_render` 滚动定位；网格改为 `minmax(320px, 1fr)` 自适应列；`stale` 横幅加刷新按钮。两视图字号全部改走 `theme.typography`，无需新增 i18n 键。
- 测试：新增 Trends/Launchpad `VisualTestContext` 渲染（含 4 种错误横幅、`stale`、0 平台筛空、离页清理）、回填补丁与过期世代丢弃、脉冲 `discussion_node_id`、网格列数、名次标签用例。`cargo fmt --all -- --check`、`cargo test -p yezi-gpui`（172 passed）、`cargo clippy --workspace --all-targets -- -D warnings` 全部通过。
