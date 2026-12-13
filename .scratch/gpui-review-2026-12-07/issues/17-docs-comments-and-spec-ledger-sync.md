# Issue 17: Final Sync — Docs, Change-History Comments, Missing Tests & Spec Ledger

Status: resolved
Batch: Batch 9 (Final Verification & Docs Sync — 在全部功能修复与重构完成后执行)
Severity: Medium (S-26, S-27, G1-a1, G1-a4, G2-a3, G2-b1, G6-a4, G6-c9)
Exclusive Files:
- `CONTEXT.md`
- `README.md`
- `README.zh-CN.md`
- `docs/adr/0035-gpui-native-frontend-architecture.md`
- `docs/count-display.md`
- `docs/notifications.md`
- `.scratch/gpui-migration/map.md`
- `.scratch/gpui-migration/parity-ledger.md`
- `crates/yezi-gpui/src/**`（补充 3 个缺失的回归测试，以及全仓生产注释收口）
- `crates/yezi-core/src/**`, `xtask/src/**`, `packaging/windows/*.{nsi,nsh}`（仅注释清理）

## Findings

1. **正式文档残留过期 Web/CSS/React 标识、错误计数与自相矛盾描述**（S-26, G2-a3, G2-b1, G6-c9）
   - `docs/adr/0035-gpui-native-frontend-architecture.md:20, 39`：写 `AppEvent（8 个变体）`（实际 9 个，若保留 `ViewNearBottom` 则同步文档），且正式 ADR 引用临时目录 `.scratch/gpui-migration/parity-ledger.md`。
   - `CONTEXT.md:52, 61, 72, 75, 77`：残留 `moveInToDraft`、`verified-badge-local`、`visitSeed`、`AffinityPrivacyRow`、`.status-tag`。
   - `docs/count-display.md:7-8, 16-19, 23-28, 73, 83`：残留 CSS 变量、`h3`/`<option>`/`textContent`/`.status-tag`/`*-count` DOM 术语。
   - `docs/notifications.md:19-22, 32, 34`：残留 `--status-*`/`--brand-*`/`--text-*` CSS 变量与 `<InlineNotice>`。
   - `README.md:14, 38, 40, 65, 122` & `README.zh-CN.md:14, 38, 40, 122`：引用不存在的 `Settings → Catalog`（实为 `Network & Data`）、JSX `<LaunchpadCard>`，且对 macOS 是「仅源码构建」还是「提供未签名 `.app/.dmg`」前后矛盾。
   - 同步 `ADR-0035` / 规格文档中的实际实现口径（含 `AppCard` `36×36` vs Issue 06 `40×40`、Windows NSIS `MUI_PAGE_LICENSE`、`db` 升级号与真实 `3ce119d` 说明）。
2. **大量生产代码注释写成变更史、已删除 Tauri/React 基线引用或内部 Group/Issue/Spike 编号**（S-27）
   - Core / Packaging / Xtask：`crates/yezi-core/src/{events.rs:1, lib.rs:51, runtime.rs:19, db/settings.rs:132, services/catalog_sync.rs:93, services/launchpad.rs:1, services/oauth.rs:6, services/system.rs:26, services/history.rs:181, icons/lanes.rs:5, icons/cache.rs:435, github/asset_fetch.rs:122, z_log.rs:296/366/918, self_update/install.rs:21}`、`packaging/windows/{installer.nsi:1, utils.nsh:1}`、`xtask/src/icons.rs:8-31`。
   - GPUI（对照 `15`/`16` 重构后的实际文件路径统一清理）：原 `crates/yezi-gpui/src/{app_runtime.rs:231, assets.rs:58/70, i18n.rs:538, deeplink_router.rs:1, theme/palette.rs:91, components/app_card.rs:26/35/1338, shell/main_shell.rs:20/124/133/142, shell/sidebar.rs:1, shell/titlebar.rs:1/25/347, stores/app_event.rs:1/38/41-56/76, stores/navigation.rs:35/119, stores/platform_filter.rs:8, stores/starred_store.rs:1/5, utils/mod.rs:1, utils/app_helper.rs:1/223/403/411, utils/collection_share.rs:1, utils/launchpad_submit.rs:1, utils/share_badge.rs:1, views/mod.rs:1/97/147/215/275, views/view_shell.rs:1, modals/launchpad_discussion.rs:1, modals/launchpad_submit.rs:1, modals/share_badge.rs:1}`。其中 `services/history.rs:181`、`utils/app_helper.rs:403`、`app_card.rs:35`、`app_event.rs:38` 存在描述与实现不符。
3. **迁移账本统计、标签说明与 3 个缺失 Rust 测试**（G1-a1, G1-a4, G6-a4, G6-c9）
   - `git show-ref` 中无 `refs/tags/gpui-baseline`（补打或更正文档基线说明）；`parity-ledger.md:3` 基线写 `3ce119d` 且 `L43` 写 `165` 个基线测试（实际 158 个）；说明 `builtin-alternatives.json` 与 `CoreEvent::DownloadProgress` (`DownloadProgressPayload`) 口径。
   - `parity-ledger.md:471, 472, 475` 3 个标 `done` 测试项无对应 Rust 测试（`SearchResultsView.online-more`、`useOnlinePullToLoadMore`、`TrendsView.localBadge`）。
   - `map.md:3` 仍写 `Planning Complete`，需更新当前状态并保留供 `18`（人工真机基准）填写的空位模板。

## Acceptance Criteria

- [x] 更新 `CONTEXT.md`、`ADR-0035`、`docs/count-display.md`、`docs/notifications.md`、`README.md`、`README.zh-CN.md`，彻底移除过期 Web/CSS/React/Tauri 术语、修正路由/变体计数/图标尺寸/macOS 构建说明，并去掉 ADR 对 `.scratch/` 的引用。
- [x] 全仓清理生产代码中的变更史、已删除 Tauri/React 引用、Group/Issue/Spike 编号及错位注释（保留仅说明现状与非显而易见原因的注释）。
- [x] 补齐 `parity-ledger.md:471, 472, 475` 对应的 3 个 Rust 回归测试；修正 `map.md` / `parity-ledger.md` 基线与测试统计口径（需人工真机采集的数据交 `18`）。
- [x] `cargo test --workspace` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 文档：`CONTEXT.md`/`docs/count-display.md`/`docs/notifications.md` 改用 Rust 标识（`AppStore::move_in_to_draft`、`VerifiedBadgeVariant::Local`、`AffinityPrivacySection`、`StatusTag`、`palette.*` 字段）；ADR-0035 改为 `AppEvent` 9 变体、`AppIconFrameSize::Md` 36×36、NSIS `MUI_PAGE_LICENSE`、v9→v10 `ui_prefs` 迁移事实并去掉 `.scratch/` 引用；README 双语改为 `Settings → Network`、macOS 提供未签名 `.app.tar.gz`/`.dmg`。
- 注释：core/gpui/xtask/NSIS 清除变更史、Tauri/React 对标、Group/Issue/Spike 编号，修正 `app_event.rs`（9 变体）、`app_card.rs`（主操作状态）、`history.rs`（导出入口）等错位描述；保留 Tauri 稳定版兼容性的「为什么」说明。
- 测试：新增 `views::search::tests::{online_load_more_appends_next_page_only_when_more_pages_and_idle, near_bottom_pull_loads_one_online_page_per_cooldown_window}` 与 `views::trends::trend_card::tests::trend_row_local_badge_follows_local_library_hits_with_verified_priority`（抽出 `resolve_trend_summary`）。
- 账本：`parity-ledger.md` 基线改为提交 `3ce119d`（无 `gpui-baseline` 标签，注明 `b982078` 合入、`builtin-alternatives.json`/`DownloadProgressPayload` 口径），第 150/151/154 行指向新测试；`map.md` 状态更新、158 个基线测试，§6 保持原结构留给 18。
- 验证：`cargo fmt --all -- --check`、`cargo test --workspace`（core 1050 + gpui 205 等全部通过）、`cargo clippy --workspace --all-targets -- -D warnings` 均通过。
