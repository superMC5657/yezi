# Issue 04: 趋势榜视图（`TrendsView`）与富卡补全管道

Status: ready-for-agent
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/TrendsView.tsx`、`src/views/TrendsView/*` 与 `src/services/trends/*`，在 GPUI 中完整实现 6 大开源趋势榜单、语言与分类筛选、SWR 缓存与离线降级提示、批量富卡补全（`enrich_trend_repos`）以及 `IconFetch` 趋势通道世代门控。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/trends/**`（新建：`mod.rs`、`trend_session.rs`、`trend_card.rs`）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **6 大趋势榜与选项持久化（对标 `useTrendBoard.ts`）**：
   - 支持 `daily`（今日热门）、`weekly`（本周飙升）、`monthly`（本月榜单）、`new`（新锐项目）、`rising`（潜力新星）、`healthy`（高活跃度）6 档榜单分段切换 + 编程语言筛选下拉 + 强制刷新按钮；
   - 上次选中的 `TrendBoardId` 与语言选项持久化至 `ui_prefs`（`ui.trends.opts`，取代基线 `localStorage` 键 `yezi.trends.opts`），下次打开自动恢复，默认值与基线 `useTrendBoard.ts` 一致。
2. **榜单会话、SWR 缓存与富卡补全（对标 `useTrendSession.ts` & `useTrendEnrichment.ts`）**：
   - 每次切换榜单/语言/手动刷新递增 `board_gen: u64`（用于作废过时异步回包与 `IconStore` 趋势通道世代门控）；
   - 调用 `yezi_core::services::trends::get_trend_board(board, language, category, force_refresh)`：
     - 先利用 `CatalogStore.full_merged_catalog_apps` + `get_repo_cards_batch` 立即水合已收录或已缓存的富卡（零闪烁首屏）；列表使用 Group 2 Issue 06 的 `AppRowList`；
     - 对缺失平台/简介/图标的未收录仓，在当前 `board_gen` 有效前提下调用 `enrich_trend_repos(repos, board, board_gen)` 批量补全并触发后台 `IconFetch` 趋势流式补图；
   - **降级与错误横幅（遵循 `docs/notifications.md`）**：
     - `stale == true`：顶部展示 `warning` `StatusBanner`（提示当前为缓存快照 + 「重新获取」按钮）；
     - `status == Error`：按 `TrendsErrorKind`（`network` / `timeout` / `rate-limited` / `unavailable`）展示对应错误引导与重试按钮。
3. **趋势卡片与排名视觉（`trend_card.rs`，遵循 D4 单色+排名点缀规范）**：
   - 左侧/左上展示榜单序号（Top 3 使用克制语义强调色，其余单色等宽/tabular 数字）；
   - 展示星数与本周期增量 `+{stars_gained}`（仅上游明确提供增量时显示，绝不回退为总星数）；
   - 完整支持已收录蓝标 / 本地收录黄标 / 未收录「移入收录」按钮 / 已安装态 / 快捷安装 / 收藏与作者主页跳转；
   - 向 `PlatformFilterStore` 上报当前趋势榜单的 6 平台分布，平台筛空展示 `FilterEmptyState`。

## Acceptance Criteria

- [ ] 单元测试覆盖：快速连切榜单时旧 `board_gen` 的富卡回包与图标事件被正确丢弃；`stars_gained` 缺失时不渲染虚假增量；`stale=true` 与 4 种 `TrendsErrorKind` 正确映射横幅状态。
- [ ] GPUI headless 测试验证：切榜、强刷、平台过滤与侧栏分布上报全部准确闭合。
- [ ] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA）。
- [ ] `cargo test -p yezi-gpui trends` 全部通过。
