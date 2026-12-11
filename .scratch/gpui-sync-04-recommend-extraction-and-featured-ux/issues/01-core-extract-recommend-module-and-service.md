# Issue 01: `yezi-core` 抽离独立 `recommend/` 模块与 `services/recommend.rs`

Status: resolved
Blocked by: —

## Summary

完整移植 `main` 提交 `254bc1c0`（及 `75eb5895` 对应格式清理）至 `yezi-core`：将推荐引擎从 `github/` 整体抽离至顶层模块 `crates/yezi-core/src/recommend/`，并将推荐/画像服务从 `services/catalog_featured.rs` 与 `services/catalog_feed.rs` 抽离至 `crates/yezi-core/src/services/recommend.rs`，同步更新 `facades.rs`、`yezi-gpui` 导入路径、`CONTEXT.md` 与相关 ADR。

## Scope

- Allowed to modify:
  - `crates/yezi-core/src/lib.rs`
  - `crates/yezi-core/src/recommend/{mod,profile,similarity,sync,text,score,featured,featured_tests,eval_tests,tests}.rs`（新建/迁入）
  - `crates/yezi-core/src/github/{mod.rs,affinity/**,affinity_text.rs,affinity_eval_tests.rs,catalog_feed_score.rs,featured.rs,featured_tests.rs}`（迁移与清理）
  - `crates/yezi-core/src/github/{catalog_service/*,developer_starred.rs,developer_starred_tests.rs}`（更新导入路径）
  - `crates/yezi-core/src/services/{mod.rs,recommend.rs,catalog_featured.rs,catalog_feed.rs,catalog_detail.rs,oauth.rs,facades.rs}`
  - `crates/yezi-gpui/src/**`（仅同步受影响的类型导入路径，如 `AffinityProfileSummary` / `FeaturedPageResponse` / `SHELF_SIZE` 等）
  - `CONTEXT.md`
  - `docs/adr/{0023,0024,0030,0031}-*.md`
- Do not modify:
  - 推荐算法数值、打分公式与推荐行为本身（纯结构抽离，保持行为 100% 等价）

## Implementation Details

1. **参考基线**：对标 `git show 254bc1c0` 与 `git show 75eb5895 -- src-tauri/src/recommend/ src-tauri/src/commands/recommend.rs`。
2. **核心文件映射**：
   - `github/affinity/{mod,profile,similarity,sync,tests}.rs` → `recommend/{mod,profile,similarity,sync,tests}.rs`
   - `github/affinity_text.rs` → `recommend/text.rs`
   - `github/affinity_eval_tests.rs` → `recommend/eval_tests.rs`
   - `github/catalog_feed_score.rs` → `recommend/score.rs`
   - `github/{featured.rs,featured_tests.rs}` → `recommend/{featured.rs,featured_tests.rs}`
   - `services/catalog_featured.rs` + `services/catalog_feed.rs` 中的画像/兴趣种子/负反馈/信号同步逻辑 → `services/recommend.rs`（移除 `services/catalog_featured.rs`）。
3. **门面与 `yezi-gpui` 适配**：
   - `services/facades.rs` 对外方法名与签名保持稳定（`CatalogFacade::get_featured_page`、`SocialFacade::{get_affinity_profile_summary,save_interest_seeds,dismiss_featured,clear_feed_feedback,sync_affinity_signals}`），内部委派至 `services::recommend`。
   - 更新 `yezi-gpui` 中对 `yezi_core::services::catalog_feed::AffinityProfileSummary`、`yezi_core::github::featured::*` 等直接路径的引用指向 `yezi_core::services::recommend::*` / `yezi_core::recommend::*`。
4. **文档路径对齐**：
   - 同步 `CONTEXT.md`（本地亲和度画像路径 `crates/yezi-core/src/recommend/`）及 ADR-0023 / 0024 / 0030 / 0031 中的模块路径引用。

## Acceptance Criteria

- [x] `crates/yezi-core/src/github/affinity/`、`github/featured.rs`、`github/affinity_text.rs`、`github/catalog_feed_score.rs` 与 `services/catalog_featured.rs` 均已彻底迁出并删除；
- [x] `cargo test -p yezi-core recommend::`、`cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` 全部通过；
- [x] `CONTEXT.md` 与 ADR-0023 / 0024 / 0030 / 0031 中无失效的 `github/affinity` 旧路径。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `2179bfa`, `b16ee1f`.
