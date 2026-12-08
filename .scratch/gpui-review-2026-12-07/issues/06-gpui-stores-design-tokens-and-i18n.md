# Issue 06: `DownloadStore` State Machine, `ui_prefs` SSOT, Typography & Core Glossary/i18n

Status: resolved
Batch: Batch 3 (GPUI Stores, Cards, Design Tokens & i18n；在 `05` 之后执行)
Severity: Critical (S-04, S-07, S-10, S-17, S-24, G2-a1, G2-a2, G2-a3, G2-c4, G2-c8, G2-c9, G3-c5, G3-c10)
Exclusive Files:
- `crates/yezi-gpui/src/stores/app_store.rs`（下载状态机、平台筛选键、冷启动收藏计数、未本地化错误串、浏览刷新与回填机制）
- `crates/yezi-gpui/src/stores/download_store.rs`
- `crates/yezi-gpui/src/stores/platform_filter.rs`
- `crates/yezi-gpui/src/stores/selectors.rs`
- `crates/yezi-gpui/src/components/app_card.rs`（透传 `icon_bg`、`InstallActionButton` `can_launch`、`on_move_in`/`FeaturedCard` 补齐、移除 ⏳ emoji）
- `crates/yezi-gpui/src/theme/scale.rs`
- `crates/yezi-gpui/src/i18n.rs`（修正 `target: "i18n"` 为 `docs/logging.md` 规范标签）
- `crates/yezi-gpui/locales/zh-CN.json`
- `crates/yezi-gpui/locales/en-US.json`

## Findings

1. **[CRITICAL] `DownloadStore` 在安装/更新/批量更新/取消后永久卡在活跃态，且用户取消被覆写为 `Error`**（G2-c4, G4-c1）
   - `stores/app_store.rs:822-824, 1413-1466, 1510-1512, 2040-2234, 2296-2298` + `stores/download_store.rs:225-230`：安装/更新成功不标完成；`apply_update`/`batch_update_all` 失败不调 `mark_error`；`cancel_install_confirm` 调 `dismiss_task` 对活跃任务是空操作，致卡片永久禁用显示「安装中...」；用户取消被后续分支覆写成 `Error`。
2. **`InstallActionButton`「启动」模式死代码、`AppCard` `icon_bg` 透传与 `FeaturedCard`/冷启动计数缺口**（G2-a2, G2-a3, G2-c9）
   - `components/app_card.rs:226-239, 574-576, 642-657`：全仓零处调用 `.can_launch(true)`；始终渲染默认灰底未透传 `05` 在 `AppIconFrame` 新增的 `icon_bg`；`bind_app_store` 不默认接 `on_move_in` 且 `FeaturedCard` 省略部分次级标签/操作（`L764, 1150-1235`）。
   - 冷启动进入收藏页前 `sidebar_favorites_count` 漏计未收录收藏（`stores/app_store.rs:292-388`）。
   - 注：`AppCard` 图标框代码为 `36×36`（对齐基线），而原 Issue 06 文档误写 `40×40`，代码保持 `36×36`，文档口径交由阶段二账本工单同步。
3. **`ui_prefs` 平台筛选键与 `yezi-core` 权威常量分叉、已装回退与跨视图 `AppStore` 协作缺口**（S-04, G2-c8, G3-c5, G3-c10）
   - `stores/platform_filter.rs:9` 写死 `"ui.platform_filter.selected"`，未对齐 `yezi_core::db::UI_PREF_PLATFORM_FILTER`（`"ui.filter.platforms"`）。
   - `stores/selectors.rs:585-596`：`resolve_installed_platform_rows` 在目录项 `platforms` 为空时返回 `vec![]`（`Loading`）而非 `infer_installed_fallback_platforms`，导致平台筛选穿透。
   - `stores/app_store.rs:1191-1207` `reload_recent_views` 零调用，需在记录应用浏览历史时自动刷新 `RecentStrip`（或发刷新事件，供 `07`/`11` 消费）；`stores/app_store.rs:976-986` `lazy_backfill_platforms` 需在回填完成后通知或回传状态，避免 `08`（`Trends`/`Launchpad`）丢弃结果。
4. **D4 违规：CJK 字体回退栈未接入运行期 UI & 功能性 Emoji 替代单色 SVG**（S-07, G2-a1）
   - `theme/scale.rs:57-64` `ui_font_fallbacks()` 仅在测试调用，未接入运行期组件/主题。
   - `locales/{zh-CN,en-US}.json:98, 116, 465` 含 `❌` / `⚠️` / `⏳`（且 `app_card.rs:222-225` 与 `YeziIcon::LoaderCircle` 并排渲染）。
5. **领域术语表 / i18n / 日志目标全局违规**（S-10, S-17, S-24）
   - `zh-CN.json:1111`：`"stat_feedback": "已屏蔽推荐: {{count}}"` 使用禁止词「屏蔽」（应为「推荐负反馈」口径）。
   - `en-US.json:233`：`"custom_badge": "Draft"` 与中文 `"自维护"` 混淆 `Maintained` 与 `Draft`。
   - 叙述计数裸数字：`zh-CN.json:1311`（`"select_top": "全选前 {{max}}"`）、`en-US.json:1233`（`"online_armed_hint": "Loaded {{count}} · Pull to load more"`）。
   - `stores/platform_filter.rs:58` 硬编码中文 `"其他"` 泄漏到英文 UI；`stores/app_store.rs:1561` 硬编码英文 `"forge {forge} is not supported"`。
   - `i18n.rs:179-183` 使用非规范 `target: "i18n"`（违背 `docs/logging.md` §3，应改为 `"ui"` 或 `"app"`）。

## Acceptance Criteria

- [x] 修复 `AppStore` + `DownloadStore` 全生命周期状态转换（下载中/校验中/安装中/完成/取消/错误），确保取消不被覆写为 `Error`、完成或失败均解除活跃态锁定。
- [x] `InstallActionButton` 对存在可执行目标/已纳管应用正确接线 `.can_launch(...)`；`AppCard` 透传 `icon_bg`；`sidebar_favorites_count` 冷启动包含未收录收藏；对齐 `AppCard::bind_app_store` / `FeaturedCard` 缺漏；打通记录浏览自动刷新 `RecentStrip` 与 `lazy_backfill_platforms` 结果通知契约。
- [x] `platform_filter.rs` 读写统一使用 `UI_PREF_PLATFORM_FILTER`（保留旧键只读迁移回退）；`resolve_installed_platform_rows` 空目录平台走 `infer_installed_fallback_platforms`。
- [x] 将 `ui_font_fallbacks()` 接入运行期默认字体栈；移除 `locales` 中 `❌`/`⚠️`/`⏳` 并以单色 `YeziIcon` 替代；修正 `i18n.rs` 日志 `target` 为规范标签。
- [x] 修正 `stat_feedback`、`custom_badge`、裸数字量词以及 `platform_filter.rs` / `app_store.rs` 硬编码文案。
- [x] `cargo test -p yezi-gpui` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 已完成：`DownloadStore` 新增 `mark_install_succeeded`、`mark_error -> TaskFailureOutcome`（`is_cancelling`/已 `Cancelled` 时保持取消且调用方不弹失败 Toast），取消后迟到进度帧不再复活任务；`AppStore` 安装/更新/批量更新逐项收尾，门禁挂起与 `cancel_install_confirm` 改为 `remove_task`。「校验中」沿用 `last_core_state`/`verified`，未新增状态枚举（避免改动 `download_task_row.rs` 穷尽匹配）。
- `AppCard`：`bind_app_store` 按 `selectors::can_launch_installed` 接 `.can_launch(...)`、默认接 `move_in_to_draft`；图标透传 `icon_bg`；`FeaturedCard` 补关注按钮、自维护/趋势/替代/forge 标签与移入按钮。
- `AppStore`：冷启动 `hydrate_uncataloged_favorites` 让侧栏收藏计数含未收录收藏；新增 `record_app_view`（写入后刷新 `RecentStrip`，供 `11` 替换详情弹窗直连）；`lazy_backfill_platforms_then` 回传 `PlatformBackfillOutcome` 并递增 `platform_backfill_generation`（供 `08`）；forge 不支持文案走 `custom.move_in_forge_unsupported`。
- `platform_filter.rs`：键对齐 `yezi_core::db::UI_PREF_PLATFORM_FILTER`，旧键 `ui.platform_filter.selected` 只读迁移；`PlatformId::label(locale)` / `format_platform_labels_localized` 取代硬编码「其他」（`launchpad_card.rs` 仍用品牌名版本，交 `08` 切换）。`selectors.rs` 空平台目录项走 `infer_installed_fallback_platforms`。
- `scale.rs` 新增 `ui_font_with_fallbacks`，在 `MainShellView` 根元素 `.font(...)` 接入（越出本单文件清单 1 行，`05` 的同一壳层文件）；locales 去除 ❌/⚠️/⏳，`stat_feedback`→「推荐负反馈」/`Feed dismissals`，`custom_badge`→`Maintained`，`select_top`/`online_armed_hint` 补量词；`i18n.rs` 日志 target 改为 `ui`。
- 实测：`cargo fmt --all -- --check`、`cargo test -p yezi-gpui`（163 passed）、`cargo clippy --workspace --all-targets -- -D warnings` 均通过。
