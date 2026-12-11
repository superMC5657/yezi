# Issue 02: `yezi-gpui` 移除精选页 `HeroBanner` 同类应用小图标条

Status: resolved
Blocked by: —

## Summary

对齐 `main` 提交 `dae3e38e`：从 `yezi-gpui` 精选页顶部 `HeroBanner` 移除「同类」应用小图标条与 `pick_hero_peers` 逻辑，精简主视觉卡右侧空间，使其专注于主推荐应用本身。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/featured/hero_banner.rs`
  - `crates/yezi-gpui/src/views/featured/view.rs`
  - `crates/yezi-gpui/src/views/featured/mod.rs`
  - `crates/yezi-gpui/src/views/featured/tests.rs`
- Do not modify:
  - `crates/yezi-core/**`
  - `crates/yezi-gpui/locales/**`（注意：`detail.similar.reason_category` 仍由详情页相似应用使用，不可删除）

## Implementation Details

1. **参考基线**：对标 `git show dae3e38e -- src/views/FeaturedView.tsx src/views/FeaturedView/HeroBanner.tsx src/views/FeaturedView/HeroBanner.test.tsx`。
2. **代码清理**：
   - 在 `hero_banner.rs` 中移除 `HERO_PEER_MAX`、`pick_hero_peers`、`HeroBanner.peers` 字段、`peers_row` 渲染块及相关不再使用的导入。
   - 在 `featured/mod.rs` 中移除对 `pick_hero_peers` 与 `HERO_PEER_MAX` 的 re-export。
   - 在 `featured/view.rs` 中移除 `pick_hero_peers(&row, &filtered_apps)` 调用及向 `HeroBanner::new(...)` 的 `peers` 传参。
   - 更新 `hero_banner.rs` 与 `featured/tests.rs` 中的单元测试，删除旧 `peers` 相关断言，保留 `HeroBanner` 标题、推荐理由、安装/详情操作与窄宽隐藏大图标的回归测试。

## Acceptance Criteria

- [x] `rg -n "pick_hero_peers|HERO_PEER_MAX|hero-peer-" crates/yezi-gpui/` 返回空；
- [x] `HeroBanner` 渲染干净无死代码告警，`cargo test -p yezi-gpui views::featured` 与 `cargo clippy -p yezi-gpui --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-11 — Resolved and synced to `gpui` in `2179bfa`, `b16ee1f`.
