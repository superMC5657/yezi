# Issue 03: 服务门面收敛（`yezi_core::services`）

Status: done
Blocked by: 02

## Summary

把 Issue 01 机械迁出的 `services/*.rs`（原 24 个命令文件、110 个命令）收敛为面向进程内调用的领域门面：编排逻辑留在 core、参数改为强类型、移除仅为 JSON-IPC / WebView 存在的形态（`data:` URL、字符串化路径、对话框），并补齐 GPUI 需要但基线没有的 API（本地路径图标/资产、UI 偏好存储）。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/services/**`、`crates/yezi-core/src/runtime.rs`、`crates/yezi-core/src/lib.rs`
  - `crates/yezi-core/src/db/**`（仅新增 `ui_prefs` 表/键空间与迁移）
  - `crates/yezi-core/src/icons/**`、`crates/yezi-core/src/github/**`（仅为返回路径而做的签名调整）
- Do not modify:
  - `crates/yezi-gpui/**`
  - 业务语义（排序、过滤、缓存 TTL、门禁判断与基线一致）

## Implementation Details

1. **按领域组织（覆盖基线 110 个命令 + `zlog_*`）**，入口统一为 `CoreRuntime` 上的领域访问器（`rt.catalog()`、`rt.detail()` …），每个方法接收 `&self` 并在内部持有 `Arc<AppState>` / `Arc<EventHub>`：
   - `catalog`：`search_apps`、`search_apps_online`、`enrich_trend_repos`、`get_category_apps`、`get_latest_catalog_apps`、`get_featured_page`、`sync_catalog`、`consume_startup_catalog_synced`、`get_search_list_cache`、`save_search_list_cache`；
   - `detail`：`get_app_details`、`get_similar_apps`、`resolve_collection_apps`、`get_platforms_lite`、`get_cached_app_details_batch`、`get_confirmed_icons_batch`、`get_repo_cards_batch`、`get_readme_variants`、`fetch_or_cache_asset`；
   - `custom`：`list_custom_apps`、`save_custom_app`、`delete_custom_app`、`collect_local_app`、`revert_collected_to_draft`、`withdraw_submitted`、`mark_submitted`、`get_custom_app_pr_url`、`get_custom_app_pr_payload`、`get_license_allowlist`；
   - `installer`：`get_installed_apps`、`install_app`、`download_asset`、`cancel_download`、`show_file_in_folder`、`open_folder`、`uninstall_app`、`unmanage_app`、`launch_app`、`probe_app_version`、`set_app_version`、`downloads_snapshot`；
   - `updates`：`check_for_updates`（发射 `UpdateCheckProgress` / `UpdateItemFound` / `UpdateCheckFinished`）、`get_cached_updates`、`get_update_rules`、`set_app_skip_version`、`set_app_frozen`、`set_app_hidden`；
   - `scanner`：`scan_and_match_local_apps`、`import_matched_apps`、`list_custom_scan_dirs`、`save_custom_scan_dirs`；
   - `social`：`get_favorites`、`get_favorite_entries`、`toggle_favorite`、`record_search_query`、`get_search_history`、`clear_search_history`、`remove_search_query`、`record_app_view`、`get_recently_viewed_apps`、`watch_app`、`unwatch_app`、`get_watched_apps`、`get_watch_notifications`、`check_watched_updates`、`dismiss_watch_notification`、`get_dismissed_watch_notifications`、`restore_watch_notification`、`get_affinity_profile_summary`、`save_interest_seeds`、`dismiss_featured`、`clear_feed_feedback`、`sync_affinity_signals`、`import_user_data`、`export_backup_to(path)`；
   - `forge`：`get_developer_profile`、`list_github_starred`、`get_starred_feed_cache`、`save_starred_feed_cache`；
   - `launchpad`：`get_launchpad_feed`、`sync_launchpad_discussions`、`get_launchpad_discussion`、`add_launchpad_comment`、`toggle_launchpad_upvote`、`toggle_launchpad_comment_upvote`、`toggle_launchpad_reaction`、`preflight_launchpad_submission`；
   - `oauth`：`oauth_device_start`、`oauth_device_poll`、`get_oauth_user`、`oauth_logout`、`star_app`、`unstar_app`、`fetch_starred_status`、`check_github_following`、`follow_github_user`、`unfollow_github_user`；
   - `icons`：`get_or_fetch_icon`、`cycle_app_icon`、`restore_or_fetch_icon_cycle`；
   - `trends`：`get_trend_board`；
   - `settings` / `network` / `system`：`get_runtime_config`、`get_settings`、`save_setting`、`switch_mirror`、`test_proxy`、`handle_deep_link`、`get_cli_deep_link`、`open_url`、`ui_prefs_get` / `ui_prefs_set`。
   - 删除：`select_folder`（GPUI `prompt_for_paths`）、`zlog_get_dir` / `zlog_export_bundle` 的 IPC 形态（由 Issue 04 的路径 API 取代）。
2. **路径优先（替代 `data:` URL）**：
   - `get_or_fetch_icon` 与 `fetch_or_cache_asset` 返回 `IconHit { path: PathBuf, level, .. }` / `PathBuf`（本地缓存绝对路径），保留 ADR-0025 代理感知下载、魔数验图与 LRU 配额；
   - `IconReadyPayload` 携带本地路径而非 `data:` / 远端 URL；基线中仅为 WebView 生成 `data:` 字符串的代码删除。
3. **编排下沉**：`catalog_search.rs`、`installer_install.rs`、`scanner.rs`、`updates_check.rs`、`history.rs`、`catalog_custom.rs` 中的业务编排保留在 core（它们已经是 core），清理残留的「为 IPC 拼 JSON / 字符串化错误」代码，错误统一返回 `AppError`（含可判别 `kind`，如 `UnverifiedChecksum`，供 GPUI 识别门禁）。
4. **UI 偏好存储（`ui_prefs`）**：
   - 新增键值存储（独立于 `settings`，**不进入** `export_backup_to` 白名单），承接基线 WebView `localStorage` 键：平台筛选、趋势榜选项、Star 列表选项、最近浏览遮罩、收录页分节展开偏好；
   - 值为 JSON 字符串，键名用 `ui.<domain>.<name>`；基线 `localStorage` 数据不迁移（首启回落默认值）。
5. **入参类型**：路径用 `PathBuf`，枚举（榜单、时间窗、排序、平台）用强类型，避免字符串协议；保留 snake_case 响应结构体字段名（与 `main` 合并时减少冲突）。

## Acceptance Criteria

- [x] `parity-ledger.md` 的命令清单 110 项全部映射到门面方法或标注删除原因（`select_folder`、`zlog_*` IPC 形态）。
- [x] 基线 `commands/tests.rs` 与各命令文件内测试全部通过（位于 `services/`）。
- [x] 新增单测：`get_or_fetch_icon` / `fetch_or_cache_asset` 磁盘缓存命中零网络返回存在的路径；`ui_prefs` 读写与「不出现在备份导出」；`install_app` 缺失校验清单返回可判别的 `UnverifiedChecksum` 错误。
- [x] `rg -n "data:image|base64" crates/yezi-core/src/services crates/yezi-core/src/icons` 仅剩解码/验图用途。
- [x] `cargo test --workspace` 与 `cargo clippy --workspace --all-targets -- -D warnings` 通过。

## Comments

- Converged `crates/yezi-core/src/services/**` into 15 typed domain facades (`CatalogFacade`, `DetailFacade`, `CustomFacade`, `InstallerFacade`, `UpdatesFacade`, `ScannerFacade`, `SocialFacade`, `ForgeFacade`, `LaunchpadFacade`, `OAuthFacade`, `IconsFacade`, `TrendsFacade`, `SettingsFacade`, `NetworkFacade`, `SystemFacade`) exposed directly as accessors on `CoreRuntime` (`rt.catalog()`, `rt.detail()`, ..., `rt.system()`).
- Converted icons and asset caching to local cache `PathBuf`s (`IconHit { path, level, source_url }`, `IconCycleResult { path, ... }`, `IconReadyPayload { app_id, path, source_url }`, `fetch_or_cache_asset(...) -> AppResult<PathBuf>`), removing all `data:image` base64 encoding paths while keeping inbound `data:image/...;base64,...` decoding & magic-byte validation (`decode_image_data_uri`).
- Introduced structured `AppErrorKind` with `AppError::UnverifiedChecksum { app_id, asset_name }`, typed domain enums (`Platform`, `TrendBoardId`, `LatestWindow`, `FeedbackScope`, `ReactionContent`) and `PathBuf` path arguments.
- Added `ui_prefs` SQLite table (`CURRENT_USER_VERSION = 10` + `migrate_v9_to_v10`), `Database` CRUD helpers (`get_ui_pref`, `set_ui_pref`, `remove_ui_pref`, `get_all_ui_prefs`), and `SettingsFacade::ui_prefs_get` / `ui_prefs_set` / `ui_prefs_remove`, isolated from `user_settings` and excluded from `export_backup_to`.
- Mapped all 111 baseline Tauri commands (`109` in `commands/*` + `2` in `z_log::*`) in `.scratch/gpui-migration/parity-ledger.md` Section 6 (plus `downloads_snapshot` and `ui_prefs_*`).
