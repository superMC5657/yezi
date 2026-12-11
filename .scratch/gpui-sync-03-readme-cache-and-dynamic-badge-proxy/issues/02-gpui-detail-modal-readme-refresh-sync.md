# Issue 02: `yezi-gpui` 应用详情弹窗强制刷新与 README 变体协同防竞态

Status: resolved
Blocked by: 01

## Summary

对齐 `main` 提交 `7f7ecd96` 的前端防竞态行为至 `yezi-gpui` 的 `AppDetailModal`：强制刷新详情期间暂缓并发的 README 变体请求，待主详情刷新完成后携带 `force_refresh = true` 穿透重拉变体；不缓存空变体结果；响应 `AppEvent::OAuthChanged` 与 `AppEvent::DetailCacheInvalidate` 清理陈旧变体状态。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/modals/app_detail/mod.rs`
  - `crates/yezi-gpui/src/modals/app_detail/readme_section.rs`
  - `crates/yezi-gpui/src/modals/tests.rs`（或 `app_detail` 单元测试模块）
  - `crates/yezi-gpui/src/stores/app_store/`（如需确保 `DetailCacheInvalidate` / `OAuthChanged` 正确广播至已打开的详情弹窗）
- Do not modify:
  - `crates/yezi-core/**`

## Implementation Details

1. **参考基线**：对标 `git show 7f7ecd96 -- src/components/AppDetailModal/useDetailReadme.ts src/app/hooks/useDetailCacheSync.ts src/components/AppDetailModal.readme.test.tsx`，按 GPUI 实体状态模型落地。
2. **强制刷新串行化与变体穿透（`modals/app_detail/mod.rs`）**：
   - 在 `begin_load_for_current(force_refresh, cx)` 中：
     - 当 `force_refresh == true` 时，**先清空当前 `self.readme_variants`（或标记 `pending_variants_force_refresh = true`）且不在主详情刷新在途期间提前并发调用 `load_readme_variants`**，避免旧变体响应与强制刷新产生竞态。
     - 当 `load_detail` 成功返回并 `this.req_seq == seq` 时：
       - 若本次是 `force_refresh == true`：即使 `detail.readme_variants` 为空，立即调用 `this.load_readme_variants(true, cx)`（若新 `detail` 已携带非空 `readme_variants` 则直接采用）。
       - 若非强制刷新：若 `detail.readme_variants` 非空则直接采用；否则按需调用 `this.load_readme_variants(false, cx)`。
   - `load_readme_variants(&mut self, force_refresh: bool, cx: &mut Context<Self>)` 调用 `core.detail().get_readme_variants(&id_owned, force_refresh).await`，并仅在 `this.req_seq == seq` 时应用结果；空结果不得覆盖正在保留的有效态（但强制刷新失败/返回空时应正确清除旧变体并回退主 README）。
3. **跨事件失效与切应用隔离**：
   - 监听 `AppEvent::OAuthChanged`（登出/401 失效）与匹配当前 `app_id` 的 `AppEvent::DetailCacheInvalidate`：若弹窗处于打开态，使旧变体失效并按需重刷，防止私有仓库或过期详情残留。
   - 弹窗内原地切换应用（`switch_app` / `reset_for_app`）时重置 `readme_lang` 用户手动选择标志、`variants_loading` 与 `readme_variants`，并通过 `req_seq` 严格丢弃前一个应用的滞后响应。

## Acceptance Criteria

- [x] `AppDetailModal` 触发 `force_refresh()` 时不会在主详情加载期间并发发出非强制 `get_readme_variants(false)`，主详情返回后正确触发 `get_readme_variants(true)`；
- [x] 空变体结果不锁死后续语言变体重试；切应用、OAuth 登出或 `DetailCacheInvalidate` 后无陈旧变体残留；
- [x] 新增 GPUI 单元/headless 测试覆盖上述刷新时序与竞态守卫，`cargo test -p yezi-gpui` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `e831cd9`, `84149df`.
