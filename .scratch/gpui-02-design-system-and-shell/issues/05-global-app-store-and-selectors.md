# Issue 05: 全局响应式 `AppStore` 与派生选择器（口径唯一真源）

Status: done
Blocked by: 01, 04

## Summary

在 `crates/yezi-gpui/src/stores/` 实现应用级响应式状态树与派生选择器，1:1 承接 `gpui-baseline` 上 `src/App.tsx` + `src/app/hooks/*` + `src/app/selectors*.ts` + `.scratch/view-counts-and-filter-consistency` 确立的全部跨视图数据口径，并把基线的 `window` CustomEvent 总线与 WebView `localStorage` 偏好替换为强类型 `AppEvent` 与 `ui_prefs`，保证所有视图、侧栏角标与平台芯片计数 100% 同源闭合。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/stores/mod.rs`
  - `crates/yezi-gpui/src/stores/app_store.rs`（根状态协调、启动快照装载与 `CoreEvent` 处理）
  - `crates/yezi-gpui/src/stores/catalog_store.rs`（`full_catalog_apps`、`local_library_summaries`、`full_merged_catalog_apps`、最近浏览、未收录补充池）
  - `crates/yezi-gpui/src/stores/platform_filter.rs`（`PlatformId` 6 平台枚举、`selected_platforms`、三态 `is_platform_loading`、`resolved_other_ids`、视图级 `view_platform_counts` 覆盖槽）
  - `crates/yezi-gpui/src/stores/library_store.rs`（已安装 `installed_apps`、可用更新 `updates`、更新检查流式进度、更新规则 `update_rules`、收藏 `favorite_ids`、关注 `watched_ids` & `watch_notifications`、`custom_app_entries`、OAuth 用户态、设置快照 `AppSettings`）
  - `crates/yezi-gpui/src/stores/download_store.rs`（在途与历史下载/安装/仅下载任务列表，实时消费 `CoreEvent::DownloadProgress`）
  - `crates/yezi-gpui/src/stores/navigation.rs`（合法 9 视图 `ViewType`、`ViewFocus`、视图滚动位置记忆、当前打开的弹窗栈指令）
  - `crates/yezi-gpui/src/stores/selectors.rs`（所有纯派生查询函数，便于纯单测验证）
  - `crates/yezi-gpui/src/stores/app_event.rs`（强类型进程内 UI 事件）
- Do not modify:
  - `crates/yezi-core/**`（缺口以附加式 API + 单测补齐）

## Implementation Details

1. **全站权威目录基线与搜索态物理隔离（承接 G-1 / G-2 / G-3）**：
   - `CatalogStore` 严格分离 `full_catalog_apps`（`search_apps("")` 返回，仅随启动/清单同步/隐藏规则变更刷新）与 `search_local_apps`（仅顶栏搜索非空时更新，仅 `SearchResultsView` 消费）；
   - `select_merged_catalog_apps(remote, local_library)` 合并本地自维护条目（远端优先去重，保留 `source="local"` / `status` / `added_at`）；
   - 任何本地库写操作（保存/收录/退回/提交/撤回/删除）与 `set_app_hidden` 后自动刷新 `full_catalog_apps` 与 `custom_app_entries`，并重标最近浏览行。
2. **双维设备平台筛选与视图级平台分布槽（`platform_filter.rs`）**：
   - 建模全部 6 个 `PlatformId`：`Windows`, `Macos`, `Linux`, `Android`, `Ios`, `Other`；空集合 `∅` 是合法状态（渲染 `FilterEmptyState`）；
   - 实现 `match_platform_set` 与 `match_platform_set_with_loading`（未确认空平台且加载中放行，已确认 `resolved_other_ids` 归入 `Other`）；
   - `view_platform_counts: Option<(ViewType, PlatformCounts)>`：各视图上报自身作用域的平台分布，切换视图自动清空并回落至 `full_merged_catalog_apps` 分布；
   - `selected_platforms` 持久化至 `ui_prefs`（`ui.platform_filter.selected`，取代基线 `localStorage` 键 `yezi:platform-filter:v2`，首启默认值与基线一致）；
   - 实现 `lazy_backfill_platforms`：在搜索/趋势/Star 列表中对平台字段为空的未收录行批量调 `yezi-core` `get_platforms_lite` 并写回 `resolved_other_ids` 与卡片缓存。
3. **侧栏角标与全站口径选择器（`selectors.rs`）**：
   - 全部 ID 比较经 `yezi_core::forge::canonical_lookup_id` 归一化；
   - `sidebar_updates_count`：当前 `selected_platforms` 下可更新且未 `is_frozen`、未 `is_hidden` 的已安装应用数；
   - `sidebar_favorites_count`：当前 `selected_platforms` 下的收藏数（含未收录已水合条目，不受页内临时搜索框影响）；
   - `sidebar_pending_count`：当前 `selected_platforms` 下未归档（`draft + to_submit + submitted`）条目数；
   - 已安装应用的平台解析：先查 `full_merged_catalog_apps`，缺失再查 `get_cached_app_details_batch`（含被隐藏目录项回退），仍缺失按 `install_method`（`msi/setup_exe/winget -> windows` 等）回退宿主平台，杜绝空平台筛选穿透。
4. **全量 `CoreEvent` 订阅闭环（`app_store.rs`）**：
   - 启动装载：`search_apps("")` + `consume_startup_catalog_synced` + `get_settings` + `get_favorites` + `get_watched_apps` + `get_watch_notifications` + `get_installed_apps` + `get_cached_updates` + `get_update_rules` + `list_custom_apps` + `get_recently_viewed_apps` + `get_oauth_user` + Top 30 图标预热；
   - 事件响应：
     - `CatalogSynced` -> 重载 `full_catalog_apps` + `custom_app_entries`；
     - `OAuthExpired` -> 清空私有 Star/Search 内存缓存、刷新 `oauth_user`、发 `warning` Toast；
     - `WatchUpdated` -> 刷新 `watch_notifications` 并按通知规范提示；
     - `QuotaUpdated` -> 更新 `host_quotas` 供设置页与配额指示器读取；
     - `DownloadProgress` -> 实时更新 `DownloadStore` 速率、字节数、阶段与终态；
     - `UpdateCheckProgress` / `UpdateItemFound` / `UpdateCheckFinished` -> 实时更新流式检查进度条与增量更新项（检查期间保留上一份快照，`UpdateCheckFinished` 时以 `get_cached_updates` 整体替换）；
     - `IconReady` -> 转交 `IconStore`；`AffinityUpdated` -> 发出 `AppEvent::AffinityUpdated` 供精选页/设置页重拉；
     - 事件泵报告 `Lagged` 时调用 `resync_snapshot()` 重建下载任务、更新快照、配额与 OAuth 用户态。
5. **进程内 UI 事件（`app_event.rs`，取代基线 `window` CustomEvent）**：
   - `AppEvent` 枚举覆盖基线 8 个事件：`CustomAppsChanged`（`yezi:custom-apps-changed`）、`DataImported`（`yezi:data-imported`）、`OAuthChanged`（`yezi:oauth-changed`）、`DetailCacheInvalidate { app_id }`（`yezi:detail-cache-invalidate`）、`Toast(ToastSpec)`（`yezi:toast`）、`ResetPlatformFilter`（`yezi:reset-platform-filter`）、`CatalogSynced`（`yezi:catalog-synced`）、`AffinityUpdated`（`yezi:affinity-updated`）；
   - 由 `AppStore` 实现 `EventEmitter<AppEvent>`，各视图/Store 用 `cx.subscribe` 订阅；基线中每个监听点（`useAppSubscriptions.ts`、`useDetailCacheSync.ts`、`SettingsView.tsx`、`AffinityPrivacyRow.tsx` 等）的反应在 `parity-ledger.md` 中映射到对应订阅者。

## Acceptance Criteria

- [x] 针对 `selectors.rs` 与 `platform_filter.rs` 编写完备纯 Rust 单元测试，覆盖：
  - 顶栏搜索词非空时不裁剪 `full_merged_catalog_apps` / 收藏数 / 已装数；
  - 平台全不选 `∅` 时各视图过滤结果均为空、隐藏/未收录已装应用不穿透；
  - `sidebar_updates_count` 排除 `is_frozen` 与 `is_hidden`；
  - `sidebar_pending_count` 严格等于 `draft + to_submit + submitted` 三组过滤后之和；
  - `CoreEvent` 10 类事件与 `AppEvent` 8 类事件均能在 headless 测试中正确驱动状态变更；模拟 `Lagged` 后下载终态不丢失；
  - 平台筛选选择写入 `ui_prefs` 并在重启后恢复。
- [x] `cargo test -p yezi-gpui stores` 全部通过。

## Comments

- 2026-12-06: Implemented global `AppStore` (`app_store.rs`), `CatalogStore` (`catalog_store.rs`), `PlatformFilterStore` (`platform_filter.rs`), `LibraryStore` (`library_store.rs`), `DownloadStore` (`download_store.rs`), `NavigationStore` (`navigation.rs`), pure `selectors.rs`, and strongly-typed `AppEvent` (`app_event.rs`), wired `AppStore::init(cx)` in `main.rs`, and added unit + GPUI headless tests in `stores/tests.rs`.
- Verified `cargo test -p yezi-gpui stores`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.
