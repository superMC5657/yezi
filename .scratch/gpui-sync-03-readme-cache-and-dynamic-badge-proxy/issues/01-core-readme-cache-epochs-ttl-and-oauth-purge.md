# Issue 01: `yezi-core` README 世代缓存、TTL=0 旁路、OAuth 清理与并发写回防护

Status: resolved
Blocked by: —

## Summary

完整移植 `main` 提交 `7f7ecd96` 的后端部分至 `yezi-core`：在 `github/readme_fetch.rs` 引入世代屏障与 `README_VARIANTS_MEMO`、修复 `ttl_secs <= 0` 缓存旁路、接入 `oauth::revoke_oauth_session` 登出清理，并将 `get_readme_variants(..., force_refresh)` 收口至 `repositories/detail_service.rs::resolve_readme_variants` 及并发 `resolve_github_detail` 变体回填。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/github/readme_fetch.rs`
  - `crates/yezi-core/src/github/catalog_service/mod.rs`（若 `fetch_readme_variants` 需透传 `ttl_secs: Option<i64>`）
  - `crates/yezi-core/src/repositories/detail_service.rs`
  - `crates/yezi-core/src/repositories/detail_service_tests.rs`
  - `crates/yezi-core/src/oauth/mod.rs`
  - `crates/yezi-core/src/oauth/revoke_tests.rs`
  - `crates/yezi-core/src/services/catalog_detail.rs`
  - `crates/yezi-core/src/services/facades.rs`
- Do not modify:
  - `crates/yezi-gpui/**`（若 `DetailFacade::get_readme_variants` 新增 `force_refresh: bool` 参数，仅做调用点最小编译同步 `false`，完整弹窗逻辑留给 Issue 02）

## Implementation Details

1. **参考基线**：逐项对标 `git show 7f7ecd96 -- src-tauri/src/{github/readme_fetch.rs,repositories/detail_service.rs,repositories/detail_service_tests.rs,oauth/mod.rs,oauth/revoke_tests.rs,commands/catalog_detail.rs}`。
2. **世代屏障与内存备忘（`github/readme_fetch.rs`）**：
   - 新增 `README_VARIANTS_MEMO`（上限 `README_MEMO_CAP = 512`）、`README_EPOCH_SEQ`、`README_FLOOR_EPOCH`、`README_EPOCHS`。
   - 提供 `current_readme_epoch(clean_id)`、`invalidate_readme_cache(owner, repo, clean_id)`（清除对应分支/根目录/变体备忘并推进该应用 epoch）、`clear_readme_memos()`（全局清空三张内存表并推进 `README_FLOOR_EPOCH`）。
   - 提供 `cached_readme_variants_since(clean_id, ttl_secs, min_written_at)` 与 `store_readme_variants_memo(clean_id, variants, ttl_secs)`；`ttl_secs <= 0` 时绝不读也不写任何内存缓存（包括 `store_default_branch` / `store_root_paths`）。
   - `fetch_readme_variants` 接受可选 `ttl_secs: Option<i64>`，强制刷新时传 `Some(0)` 跳过全部内存快径。
3. **OAuth 吊销清理（`oauth/mod.rs` & `revoke_tests.rs`）**：
   - 在 `oauth::revoke_oauth_session` 中调用 `crate::github::readme_fetch::clear_readme_memos()`，并在 `revoke_tests.rs` 新增回归测试验证登出/401 后分支/根目录/变体内存表清空且世代抬升。
4. **详情决议与变体收口（`repositories/detail_service.rs` & `services/catalog_detail.rs` & `facades.rs`）**：
   - 新增 `detail_service::resolve_readme_variants(state, sources, clean_id, force_refresh)`：
     - `force_refresh == true` 时先 `invalidate_readme_cache`，以 `fetch_ttl = 0` 直探远端；
     - 非强制且 `ttl_secs > 0` 时依次查 `db.get_app_detail(clean_id, Some(ttl_secs))` 与 `cached_readme_variants_since`；
     - 拉取完成后仅当 `current_readme_epoch(clean_id) == start_epoch && !variants.is_empty()` 才写入内存备忘与 DB，阻断在途旧响应回流。
   - 在 `resolve_github_detail` 中：强制刷新前先 `invalidate_readme_cache`；落盘前若 `!is_force && readme_variants.is_none() && is_stale != Some(true)` 且世代未变，从 `cached_readme_variants_since` 回填并发先完成的变体（版本变更时以 `req_started_secs` 过滤旧版本变体），避免 `upsert_app_detail` 抹掉 `readme_variants_json`。
   - `services/catalog_detail.rs::get_readme_variants` 与 `DetailFacade::get_readme_variants(&self, app_id: &str, force_refresh: bool)` 统一委派给 `resolve_readme_variants`。

## Acceptance Criteria

- [x] `detail_service_tests.rs` 与 `oauth/revoke_tests.rs` 新增并全部通过以下测试：
  - `force_refresh` 跳过 DB 与内存备忘并拉取新变体；
  - `detail_ttl_secs == 0` 时不读写分支/根目录/变体内存缓存；
  - 在途 `resolve_readme_variants` 遇强制刷新或 `revoke_oauth_session` 推进 epoch 后，旧结果不得回写 DB 或内存；
  - `resolve_github_detail` 晚于 `resolve_readme_variants` 落盘时保留已拉取变体（且版本切换时拒绝旧版本变体）；
- [x] `cargo test -p yezi-core` 与 `cargo clippy -p yezi-core --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `e831cd9`, `84149df`.
