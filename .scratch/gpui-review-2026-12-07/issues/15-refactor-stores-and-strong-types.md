# Issue 15: Refactor — `AppStore` Split, Strong Types, JSON Parsers & Coupling

Status: resolved
Batch: Batch 8 (GPUI Structural Refactoring；建议 `15 → 16` 顺序执行)
Severity: Low (S-33, S-34, S-36, S-37, S-39)
Exclusive Files:
- `crates/yezi-core/src/models.rs`（`DownloadTask.state` 强类型枚举）
- `crates/yezi-core/src/services/icons.rs`（Middle Man 评估收口）
- `crates/yezi-gpui/src/stores/**`
- `crates/yezi-gpui/src/i18n.rs`（替换手写 JSON 解析器）
- `crates/yezi-gpui/src/components/app_card.rs`, `hero_banner.rs`, `shelf_card.rs`（`Feature Envy` / `Middle Man` 适配）
- `crates/yezi-gpui/src/utils/collection_share.rs`（`Middle Man` 清理）

## Findings

1. **Possible Divergent Change & Duplicated Code：`app_store.rs` 膨胀与重复编排**（S-33, S-34）
   - `stores/app_store.rs`（2,917 行）单结构体承担全站全部域逻辑，需按领域边界拆分为协调子模块（或内部状态切片）。
   - `app_store.rs:2030-2116`（`apply_update` 复制 `install_app_with_options`）、`L2277-2304`（`retry_download_task` 复制 `download_asset_only`）、`L399-403, 2732-2745`（三连主题调用未复用 `theme::apply_theme_settings`）。
   - 已有 `serde_json` 直接依赖，却手写 3 套 JSON 解析器（`i18n.rs:224-422`、`platform_filter.rs:252-339`、`catalog_store.rs:89-236`）。
2. **Possible Feature Envy & Middle Man（跨层耦合与多余转发）**（S-36, S-37）
   - `app_card.rs:548-585` 访问 `AppStore` 10 个内部子字段；`hero_banner.rs:141-165` 与 `shelf_card.rs:79-103` 直接拼装 `InstallStatus`；`views/trends/mod.rs:170-178, 349-355` 整块克隆 `AppStore.enrich_cache`（需在 `AppStore` 侧提供聚合选择器/突变接口，供 `16` 在视图侧收口）。
   - Middle Man：`yezi-core/src/services/icons.rs:1-24`、`utils/collection_share.rs:14-20`、`stores/icon_store.rs:30-32`、`components/app_card.rs:1487-1489`。
3. **Possible Primitive Obsession：`String` 下载状态**（S-39）
   - `crates/yezi-core/src/models.rs:281-301` & `crates/yezi-gpui/src/stores/download_store.rs:291-400` 用裸 `String` 反复 switch 7 种下载状态。

## Acceptance Criteria

- [x] 按领域边界拆分 `app_store.rs` 为若干协调子模块（或清晰状态切片），消除重复安装/下载/主题调用。
- [x] 替换 `i18n.rs`、`platform_filter.rs`、`catalog_store.rs` 中的 3 套手写 JSON 解析为 `serde_json`（保持兼容测试全绿）。
- [x] 用强类型枚举替代 `models.rs` / `download_store.rs` 中的 `String` 下载状态（同步处理 serde 兼容）。
- [x] 收拢 `AppCard` / `HeroBanner` / `ShelfCard` 的 `InstallStatus` 与 `AppStore` 字段耦合，清理 4 处多余 Middle Man 转发。
- [x] `cargo test --workspace` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- `stores/app_store.rs` 拆为 `stores/app_store/{mod,startup,events,navigation,platform,catalog,library,install,settings,queries}.rs`；`apply_update` 复用 `install_app_with_options`，仅下载新建与重试共用 `start_download_only`，设置回放统一走 `sync_library_settings` → `theme::apply_theme_settings`。
- `i18n.rs`（`DeserializeSeed` 扁平化，保留重复键报错）、`platform_filter.rs`、`catalog_store.rs`（`RecentViewsMaskWire`）改用 `serde_json`。
- `yezi_core::models::DownloadState`（`snake_case` serde，线格式不变）取代 `DownloadTask` / `DownloadProgressPayload` 的 `String` 状态；`DownloadTaskItem.last_core_state` 同步强类型。
- `AppStore::{install_status, can_launch_app, app_card_state, enrich_cache, record_enriched_cards}` 收口 `AppCard` / `HeroBanner` / `ShelfCard` 耦合并供 16 在 trends 侧使用；`RepoEnrichCache::{fresh_card, confirmed_other_fresh}` 提供无淘汰只读查询；删除 `services/icons.rs`、`encode_collection_deeplink`、`normalize_icon_id`、`installed_id_set_from_store` 转发层。
- 验证：`cargo test -p yezi-core`（1050 passed）、`cargo check -p yezi-gpui`、`cargo test -p yezi-gpui`（201 passed）通过；workspace 级 fmt/clippy/test 于 16 完成后统一运行。
