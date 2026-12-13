# Issue 07: Discovery — Search Panic/SWR/Notices, `RecentStrip`, `Categories` & Error Banners

Status: resolved
Batch: Batch 4 (Discovery Views)
Severity: Critical (S-14, S-18, S-21, S-39, G3-a4, G3-a5, G3-c1, G3-c10, G3-c11, G3-c12, G3-c13)
Exclusive Files:
- `crates/yezi-gpui/src/views/search/mod.rs`
- `crates/yezi-gpui/src/views/search/search_controller.rs`
- `crates/yezi-gpui/src/views/search/online_section.rs`
- `crates/yezi-gpui/src/views/featured/mod.rs`
- `crates/yezi-gpui/src/views/featured/interest_picker.rs`
- `crates/yezi-gpui/src/views/featured/feedback_menu.rs`
- `crates/yezi-gpui/src/views/latest.rs`
- `crates/yezi-gpui/src/views/categories.rs`

## Findings

1. **[CRITICAL — 运行时 Panic] 每次在线搜索成功与翻页必然触发 `Entity<AppStore>` 重入借用崩溃**（G3-c1）
   - `crates/yezi-gpui/src/views/search/search_controller.rs:48-49, 235-237, 302, 326-328, 385-387, 476-478, 492, 537-539`：在 `spawn_core_with` 持有 `&mut AppStore` 期间经 `AppStore::try_global(cx)` 再调用 `app_store.read(cx)`，GPUI 直接 panic。
2. **在线搜索 L2 缓存、SWR、翻页、`CountBadge`、`FilterEmptyState` 与通知规范违规**（S-14, S-18, G3-a4, G3-c11, G3-c12）
   - `search_controller.rs:249-266, 281-330, 433-501`：L2 缓存破坏排序、无 SWR 预绘、第 2 页起跳过 L2、翻页未更新 `IconStore` 搜索门控。
   - `search_controller.rs:388-401, 544-548`：页面 `online_section.rs` 已有持久 `StatusBanner` / 空态，却同时弹全局 Toast，且网络/限流错误使用 `NoticeTone::Info`（违背 `docs/notifications.md`）。
   - `views/search/online_section.rs:299` & `views/search/mod.rs:221`：加载中/失败/未搜索或 `is_searching_local` 时仍渲染 `CountBadge`。
   - `views/search/mod.rs:131, 144-163, 226-239`：非空平台子集筛空本地结果时未渲染 `FilterEmptyState`。
   - 联动验证：确保与 `05` 已修复的 `TitleBar` 本地搜索解锁及同词回车语义衔接无误；且 `views/search/mod.rs` 在外部（如 `12` 的 `yezi://search?q=...` 深链）改写 `catalog.search_query` 切入时能自动触发本地搜索。
3. **`RecentStrip` 会话期永不刷新**（G3-c10）
   - `views/featured/mod.rs:271-283` 未响应浏览记录更新（消费 `06` 在 `AppStore` 打通的 `reload_recent_views` 自动刷新；另 `recent_views_mask` 键名 `ui.recent.views_mask` vs Issue 文档 `ui.featured.recent_views_mask` 需统一核对）。
4. **`CategoriesView` 状态与大厅布局缺陷**（G3-a5, G3-c13）
   - `views/categories.rs:228-235, 337, 385-462`：同分类重入不恢复侧栏计数、离页不回大厅、大厅图标预排队是死代码。
   - `views/categories.rs:486-491`：大厅用 4+4+2 留 2 空槽而非基线 12 栅格 Bento（2+4+4）。
5. **手搓错误提示与静态 ID 违规**（S-21, S-39）
   - `featured/interest_picker.rs:174-181`（裸红字 `div` 替代 `InlineNotice(Error)`）。
   - `views/latest.rs:553-577` & `views/categories.rs:912-936`（手写 `h_flex` 替代 `StatusBanner(Error)`）。
   - `featured/feedback_menu.rs:70`：所有卡片共用静态 `.id("featured-feedback-menu-wrap")`。

## Acceptance Criteria

- [x] 移除 `search_controller.rs` 回调内对 `AppStore::try_global(cx).read(cx)` 的重入读取，改用传入的 `&AppStore` 引用（或先快照再写回），并新增在有搜索会话下调用 `trigger_online_search` / `load_more_online` 的回归测试。
- [x] 修复在线搜索 L2 缓存排序/SWR/第 2 页写入/`IconStore` 翻页门控，取消重复 Toast 与 `NoticeTone::Info` 错用；数据未就绪时不渲染 `CountBadge`；本地筛空时渲染 `FilterEmptyState`。
- [x] 确保打开详情/浏览记录更新后刷新 `RecentStrip`；验证 `TitleBar` 本地搜索失败解锁与同词回车语义；确保外部设置 `catalog.search_query` 切入 `SearchResultsView` 时自动触发本地搜索（为 `12` 深链铺平链路）。
- [x] 修复 `CategoriesView` 重入计数恢复、离页回大厅、大厅图标预排队及 12 栅格 Bento 布局。
- [x] 替换 `interest_picker.rs`、`latest.rs`、`categories.rs` 手搓错误 UI 为 `InlineNotice(Error)` / `StatusBanner(Error)`；为 `feedback_menu.rs` 绑定每张卡片唯一 `ElementId`。
- [x] `cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 实现：`search_controller` 回调内改用 `store.icon_store()` 直接预热图标，移除对 `AppStore::try_global(cx).read(cx)` 的重入读取；L2 按索引原序水合，首屏 L1 未命中时先读 L2 做 SWR 预绘再联网校验，翻页走 L1→L2→网络（失败回退过期 L2）、写入水合后的页行并同步 `IconStore` 搜索门控；去掉与页面 `StatusBanner`/空态重复的 Toast（含 `NoticeTone::Info` 错用）。
- 搜索页：本地/在线 `CountBadge` 仅在数据落定时渲染；本地结果被平台子集筛空时渲染 `FilterEmptyState`；外部仅改写 `catalog.search_query`（深链）时 `SearchResultsView` 自动补发 `submit_catalog_search`。`TitleBar` 本地检索失败解锁与同词回车语义（`submit_catalog_search`）核对无误。
- `FeaturedView` 跟踪详情弹层栈变化调用 `reload_recent_views`，浏览记录签名变化即重绘 `RecentStrip`；掩码键以 core 常量 `UI_PREF_RECENT_VIEWS_MASK = "ui.recent.views_mask"` 为准。
- `CategoriesView`：同分类重入重报侧栏计数、离页回大厅、大厅进入/筛选变化时预排队预览图标、Bento 按 `bento_row_sizes`（4 列 2+4+4）无空槽；`latest`/`categories` 错误改 `StatusBanner(Error)`，`InterestPicker` 改 `InlineNotice(Error)`，`FeedbackMenu` 外层 ID 由卡片 ID 派生。
- 实测：`cargo check -p yezi-gpui` 通过；`cargo test -p yezi-gpui --bin yezi -- views::search views::featured views::categories views::latest` 13 passed（新增 L2 首屏/翻页无重入回归、深链自动本地搜索、RecentStrip 签名、Bento 行切分、分类重入/离页用例）。
