# Issue 12: Modals — `yezi://search` Deep Link, Collections, Import, Profile, Rules & Pipe Timeout

Status: resolved
Batch: Batch 6 (Modals & Deep Link；建议 `11 → 12` 顺序执行)
Severity: Critical (S-09, S-10, S-14, S-24, G5-a2..a5, G5-a6, G5-c2, G5-c6, G5-c8, G5-c9, G5-c10)
Exclusive Files:
- `crates/yezi-gpui/src/deeplink_router.rs`
- `crates/yezi-gpui/src/single_instance.rs`
- `crates/yezi-gpui/src/modals/collection_preview.rs`
- `crates/yezi-gpui/src/modals/collection_share.rs`
- `crates/yezi-gpui/src/modals/app_import.rs`
- `crates/yezi-gpui/src/modals/developer_profile/mod.rs`
- `crates/yezi-gpui/src/modals/developer_profile/model.rs`
- `crates/yezi-gpui/src/modals/developer_profile/profile_header.rs`
- `crates/yezi-gpui/src/modals/developer_profile/repos_list.rs`
- `crates/yezi-gpui/src/modals/rules_manager.rs`
- `crates/yezi-gpui/src/modals/share_badge.rs`

## Findings

1. **[CRITICAL — 功能失效] `yezi://search?q=...` 深链既不更新顶栏搜索框也不触发本地搜索**（G5-c2）
   - `deeplink_router.rs:108-112`：在 `05`（`TitleBar` `observe_in`）与 `07`（`SearchResultsView` 外部改词自动搜索）基础上，确保深链路由正确设置搜索词、清旧在线结果并触发搜索。
2. **`CollectionPreviewModal` & `CollectionShareModal` 缺陷**（S-14, G5-a4, G5-a6, G5-c6, G5-c8）
   - `collection_preview.rs:61-84` 未观察 `AppStore`，安装开始/完成后弹窗内状态永不更新；`L311` 未门控 loading/error 且在容器标题误设 `.hide_zero(true)`；`L477-530` 未展示应用版本。
   - `collection_share.rs:65-79` 无法从全目录勾选。
3. **`AppImportModal` 领域不变量与导航缺陷**（S-10, G5-a3, G5-c8, G5-c10）
   - `app_import.rs:30`：`MAX_CUSTOM_SCAN_DIRS = 16`，违背 `CONTEXT.md:36` 及 `settings/storage.rs:20` 的「至多 20 项」。
   - `app_import.rs:409-418, 869-884, 1083-1092`：未展示 `catalog_version`，且「管理自定义扫描路径」未定位存储分组并绕过 `AppStore::navigate`；`L546` 空闲态重新扫描 tooltip 错用 `"import_modal.scanning"`。
4. **`DeveloperProfileModal`、`RulesManagerModal`、`ShareBadgeModal` 与 4 弹窗图标缺口**（S-09, S-10, G5-a2, G5-c8, G5-c9, G5-c10）
   - `developer_profile/`：缺「排除归档 (`is_archived`)」筛选；`profile_header.rs:311` 硬编码 `"Following"`；`developer_profile/mod.rs:279-290` 叠开第二个 `AppDetailModal`。
   - `rules_manager.rs:552-591, 615-618`：隐藏规则异步完成前即关闭清空表单；直接索引 `full_catalog_apps` 漏掉本地库。
   - `share_badge.rs:67-71, 142-143, 220`：误判 `ShareBadgeKind`、在 `Render::render` 内同步修改 `AssetImageCache`、硬编码 `text_size(px(11.0))`。
   - `app_import.rs:941-945`、`rules_manager.rs:977-980, 1136-1139`、`collection_share.rs:434-436`、`collection_preview.rs:467-469`：漏传 `.remote_url_hint(...)` 且未观察 `IconStore`。
5. **`single_instance.rs` Windows 命名管道阻塞、超时与非规范日志目标**（S-24, G5-a5, G5-c10）
   - `single_instance.rs:170-177, 435-518, 532-605`：客户端读写 ACK 无 2 秒超时；Windows `Drop` 不唤醒阻塞 `ConnectNamedPipe`。
   - `single_instance.rs:195, 214, 232`：`log::warn!` 省略 `target: "app"`，落盘成非规范 `[single_instance]`（违背 `docs/logging.md` §3）。

## Acceptance Criteria

- [x] 修复 `yezi://search?q=...` 深链端到端链路：更新 `AppStore` 搜索词、同步顶栏输入框并触发本地/在线搜索。
- [x] `CollectionPreviewModal` 观察 `AppStore` 与 `IconStore`、门控 `CountBadge` 并展示版本；`CollectionShareModal` 支持从全目录勾选。
- [x] `AppImportModal` 将 `MAX_CUSTOM_SCAN_DIRS` 改为 `20`、展示 `catalog_version`、修正扫描路径设置导航与空闲 tooltip。
- [x] `DeveloperProfileModal` 增加排除归档筛选、本地化 `"Following"`、避免叠开第二个详情弹窗；`RulesManagerModal` 等待异步完成再关闭并兼顾本地库；`ShareBadgeModal` 移出 `render` 写缓存逻辑并改用 `theme.typography`。
- [x] 4 个弹窗补齐 `.remote_url_hint(...)` 与 `IconStore` 观察；Windows 命名管道补齐 2s 超时与 `Drop` 唤醒，并为 `single_instance.rs` 日志补齐 `target: "app"`。
- [x] `cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 通过。

## Comments

- 深链 `search` 改走 `AppStore::submit_catalog_search`（换词清旧在线结果、写词由 `TitleBar` 同步、立即本地检索，在线检索由 `SearchResultsView` 接力）并切 `Home`；测试补断言本地检索已完成。
- `CollectionPreviewModal` 观察 `AppStore`/`IconStore`，`CountBadge` 仅在加载完成且无错时渲染（去掉 `hide_zero`），行内展示 `latest_version`；`CollectionShareModal` 新增全目录候选池，搜索时追加命中（上限 50），已勾选全目录项保留在列表。
- `AppImportModal`：`MAX_CUSTOM_SCAN_DIRS = 20`、展示 `catalog_version`、空闲 tooltip 用 `modal_copy.rescan`、设置跳转走 `AppStore::navigate`（设置页无存储分组锚点 `ViewFocus`，跨出本单文件范围，未做分组定位）。
- `DeveloperProfileModal` 新增「排除归档」筛选、`modal_copy.stat_following`、点仓库调用 `replace_or_open_app_detail` 不再叠开详情；`RulesManagerModal` 隐藏规则成功后才收起清空表单、身份取 `full_merged_catalog_apps`；`ShareBadgeModal` 按入口判定 `ShareBadgeKind`、render 内改只读 `peek_cached`、字号用 `theme.typography.xs`。
- 4 处弹窗图标补 `.remote_url_hint` / `.icon_store` 并观察 `IconStore`；`single_instance.rs` Windows 客户端转发整体 2s 超时（辅助线程 + `recv_timeout`），`Drop` 以空连接唤醒阻塞的 `ConnectNamedPipe`/`accept`，日志补 `target: "app"`；新增 `dropping_guard_wakes_blocked_server_thread`、`share_badge_kind_follows_entry_point` 等测试。
- 验证：`cargo fmt --all -- --check`、`cargo test -p yezi-gpui`（201 passed）、`cargo clippy --workspace --all-targets -- -D warnings` 全部通过。
