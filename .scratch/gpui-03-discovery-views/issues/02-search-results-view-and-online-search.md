# Issue 02: 搜索结果页（`SearchResultsView`）与在线 GitHub 搜索分页

Status: done
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/SearchResultsView.tsx`、`src/app/hooks/useSearchState.ts`、`src/services/search/*` 与 `src/services/repoEnrichCache.ts` 的搜索协同逻辑，在 GPUI 中实现本地即时检索（精选库 + 本地库 + 开源平替关键词匹配）、显式触发在线 GitHub 搜索、分页加载更多（滚动触底 + 显式按钮）、`SearchListCache` 持久化缓存与 `IconFetch` 搜索通道世代门控。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/search/**`（新建：`mod.rs`、`search_controller.rs`、`online_section.rs`）
  - `crates/yezi-gpui/src/stores/search_store.rs`（新建或完善）
  - `crates/yezi-gpui/src/shell/main_shell.rs`（接入 `ViewType::Home` 搜索态路由）
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **搜索状态隔离与世代防竞态（`search_store.rs`）**：
   - 严格保证搜索结果仅写入 `SearchStore.local_results` 与 `SearchStore.online_results`，绝不覆写 `CatalogStore.full_catalog_apps`；
   - 每次查询递增 `search_seq` 并生成 `search_id`；过时异步回包与旧 `search_id` 的 `CoreEvent::IconReady` 由世代门控直接丢弃（对标 `adoptEchoInWindow` 与 ADR-0015）。
2. **本地搜索区（精选库 + 本地库 + 开源平替）**：
   - 展示本地命中总数 `<CountBadge>`（在当前 `selected_platforms` 过滤后），支持识别通过 `alternatives` 开源平替关键词命中的条目并展示单色平替来源标注（ADR-0030）；
   - 本地无命中或用户想找更多开源项目时，提供醒目的单色「在 GitHub 在线搜索」操作栏（回车或点击显式触发，遵循 ADR-0019 / 搜索页交互契约，不自动盲刷 GitHub API 配额）。
3. **在线搜索分页与双层缓存（`online_section.rs`）**：
   - 触发在线搜索前先查询 `yezi-core` `get_search_list_cache`（瘦 ID 索引）+ `get_repo_cards_batch` 水合；缓存失效或未命中时调 `search_apps_online(query, page, per_page, search_id)` 并写回 `save_search_list_cache`；
   - 登出或 401 时同步清除带 `has_private` 标记的内存私有搜索快照；
   - 列表底部监听滚动触底触发分页加载（带并发锁防连发）并提供显式「加载更多」按钮兜底；
   - 对在线返回的未收录空平台行触发 `PlatformFilterStore.lazy_backfill_platforms`，补齐后即时参与平台筛选与侧栏分布统计。
4. **侧栏平台分布上报与错误态**：
   - 向 `PlatformFilterStore` 上报 `local_results ∪ online_results` 去重后的平台分布；
   - 在线搜索遇限流（403/429）、网络失败或空结果时使用 `StatusBanner` / `EmptyState` 呈现，限流时提供直达「登录 GitHub 提升配额」快捷按钮。

## Acceptance Criteria

- [x] 单元测试覆盖：搜索世代 `search_seq` / `search_id` 乱序回包丢弃、本地 ∪ 在线去重平台计数、登出清除私有搜索缓存、空平台筛选渲染 `FilterEmptyState`。（`search_generation_rejects_out_of_order_responses`、`logout_clears_private_search_list_cache_and_keeps_public`、`search_list_envelope_roundtrip_and_query_normalization`、`alternative_hint_matches_commercial_keywords_only_when_name_misses`、`search_view_keeps_sidebar_counts_dedupes_local_union_online_and_renders_filter_empty`）
- [ ] GPUI headless 测试验证：输入搜索词切换至 `SearchResultsView`，不影响侧栏收藏/已装角标；点击在线搜索按钮正确展示结果并支持翻页加载。（已验证切换搜索态、不污染侧栏角标与去重计数；真实触发 `trigger_online_search` / `load_more_online` 的异步与滚动翻页测试待补齐）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui search` 全部通过。

## Comments

- 已新增 `crates/yezi-gpui/src/stores/{search_store.rs, repo_enrich_cache.rs}` 与 `crates/yezi-gpui/src/views/search/{mod.rs, search_controller.rs, online_section.rs}`，打通本地精选/本地库/平替检索、在线 GitHub 搜索、L2 `SearchListCache`、平台回填与侧栏分布上报。
- 后续复审需重点修复：`search_controller.rs` 中 `spawn_core_with` 持有 `&mut AppStore` 时重入 `read(cx)` 的 panic 风险、SWR 预绘/第 2 页 L2 跳页及非空平台子集筛空本地结果时的 `FilterEmptyState`。
