# Issue 13: Dead Code, Speculative Placeholders & Repo Hygiene

Status: resolved
Batch: Batch 7 (Cleanup — 优先于重构执行，避免重构死代码)
Severity: Low (S-35, G1-a3, G1-a4, G1-b1, G2-b1, G3-b1, G6-b1)
Exclusive Files:
- `.gitignore`
- `packaging/icons/android/**`, `packaging/icons/ios/**`（清理评估）
- `crates/yezi-core/src/{events.rs,models.rs,error.rs,services/facades.rs,self_update/manifest.rs}` 等未用类型、IPC 遗留参数与死字段
- `crates/yezi-gpui/src/{shell/main_shell.rs,views/mod.rs,components/app_card.rs,utils/app_helper.rs,stores/*,views/*,modals/*}` 等占坑桩与死字段
- `crates/yezi-gpui/locales/{zh-CN,en-US}.json`（清理死键）

## Findings

1. **占坑桩、冗余 trait 与无用字段**（S-35, G2-b1）
   - 占坑桩/冗余 trait：`app_card.rs:1491`（`_touch_click`）、`app_helper.rs:420`（`_cmp_dummy`）、`app_store.rs:522`（`let _ = TOAST_MAX_QUEUE`）、`starred_store.rs:219`（`PhantomData<SearchListCache>`）、`sidebar.rs:635`（`ArrayLenExt`）、`app_import.rs:59`（`VecLenSafe`）、`app_detail/mod.rs:787`、`similar_apps.rs:200`、`profile_header.rs:447`、`repos_list.rs:497`。
   - 死入口/死字段：`main_shell.rs:21-158`（`ModalHostRenderer`）、`views/mod.rs:276-507`（230 行 `render_placeholder_view`）、`catalog_store.rs:250`（`current_search_id`）、`download_task_row.rs:110, 350`、`favorites/mod.rs:140`（`watch_refresh_error`）、`draft_model.rs:22`（`PresetCategorySpec`）、`client_update_row.rs:57`（`cancel_tx`，若 `10` 已接入取消则保留）、`self_update/manifest.rs:49`（`PendingClientUpdate.sha256`）、`locales/*.json:206, 335`（`client_update.tauri_only` / `pending.pr.preview_only`）。
2. **`yezi-core` 未使用类型、feature 隔离与 IPC 风格遗留**（S-35, G1-a3, G1-a4, G1-b1）
   - `models.rs:544-576` 的 `Platform` 枚举零使用；`error.rs:31` 的 `AppError::NotFound` 零构造。
   - `events.rs:89-103` `EventRecorder` / `collect_for` 仅 `#[cfg(test)]` 无 `test-support` feature。
   - `yezi-core/src/services/` 遗留的大量 IPC 风格 `Option<bool>` 参数（以及确认 `services/facades.rs` 的 `export_raw_backup_to` / `ui_prefs_remove` 是否保留）。
3. **构建与打包残留**（G1-b1, G3-b1, G6-b1）
   - `.gitignore:4-60` 残留 Node/Vite/Vitest 忽略项；`packaging/icons/{android,ios}/` 残留 39 个未使用移动端图标；记录 Windows NSIS `MUI_PAGE_LICENSE` 取舍与支撑基础设施文件界定（同步给 `17` 写入文档/账本）。

## Acceptance Criteria

- [x] 移除上述全部占坑桩、冗余扩展 trait、死字段、230 行 `render_placeholder_view`、`ModalHostRenderer` 及死 i18n 键（保留 `10` 已实际启用的 `cancel_tx` 等字段）。
- [x] 收敛 `yezi-core` 零使用的 `Platform` / `AppError::NotFound` 与 IPC 风格 `Option<bool>` 签名（同步更新调用方）；评估并补齐 `test-support` feature 门控（若跨 crate 集成测试需要）。
- [x] 清理 `.gitignore` Node/Vite 残留及未使用的 `packaging/icons/{android,ios}/`。
- [x] `cargo test --workspace` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 移除占坑桩/冗余 trait（`_touch_click`、`_cmp_dummy`、`TOAST_MAX_QUEUE` 空引用、`PhantomData<SearchListCache>`、`ArrayLenExt`、`VecLenSafe`、app_detail/similar_apps/profile_header/repos_list 的 `_keep_*`）及随之失效的导入；删除 `ModalHostRenderer` 注入口、`render_placeholder_view`（未注册路由改为空容器，`with_all_routes` 已覆盖全部路由）、`catalog_store.current_search_id`、`download_task_row` 空 `icon_store` 块、`PresetCategorySpec`、`PendingClientUpdate.sha256`、i18n `client_update.tauri_only` / `pending.pr.preview_only`。`favorites::watch_refresh_error` 已不存在。
- 保留 `client_update_row.cancel_tx`：`10` 已接入取消按钮（`cancel_download` + `cancel_button_signals_cancel_tx` 测试）。
- yezi-core：删除零使用 `models::Platform`、`AppError::NotFound`/`AppErrorKind::NotFound`；services 层 `force_refresh`/`force`/`include_archived`/`allow_unverified`/`is_org`/`has_private` 由 `Option<bool>` 收敛为 `bool`（facades 原本均传 `Some(x)`，行为等价；`FollowTarget::from_is_org` 同步改为 `bool`）；删除零调用的 facade `ui_prefs_remove`（及 services 包装），`export_raw_backup_to` 被 `data_backup.rs` 使用保留。`EventRecorder`/`collect_for` 无跨 crate 使用，不新增 `test-support` feature。
- `.gitignore` 去除 npm/yarn/pnpm 日志、`node_modules`/`dist*`/`test-results`/`*.local`/`*.tsbuildinfo`/`coverage` 等 Node/Vite/Vitest 项；删除未被引用的 `packaging/icons/{android,ios}/`（35 个受控文件）。
- NSIS `MUI_PAGE_LICENSE` 维持现状：仅在 `LICENSE` 宏非空时插入许可页（由打包传参决定），待 `17` 写入文档/账本。
- 实测：`cargo check --workspace` 通过；fmt/test/clippy 与 `14` 一并在其 Comments 记录。
