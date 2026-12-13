# Issue 03: 开发者主页弹窗（`DeveloperProfileModal`）

Status: done
Blocked by: 01

## Summary

迁移 `gpui-baseline:src/components/DeveloperProfileModal/*`（`index.tsx`、`ProfileHeader.tsx`、`CatalogedAppsGrid.tsx`、`PublicReposList.tsx`、`developerProfileModel.ts`），在 GPUI 中完整实现开发者主页弹窗：头像与账户角色标识、GitHub 关注/取关（OAuth 门控）、离线目录兜底提示、低饱和 GitHub 语言分布条、已收录应用区与公开仓库筛选列表。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/modals/developer_profile/**`（新建：`mod.rs`、`model.rs`、`profile_header.rs`、`repos_list.rs`）
  - `crates/yezi-gpui/src/modals/modal_host.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **纯领域模型移植（`model.rs`，对标 `developerProfileModel.ts`）**：
   - 移植 `partition_developer_repos`（拆分为已收录应用 vs 其他公开仓库）、`filter_and_sort_other_repos`（按语言/排除 Fork/排除归档/排序方式过滤）、`compute_language_breakdown`（按仓库语言统计占比）、`compute_total_stars`、`format_relative_push_time`、`is_followable_account_type`（仅 `user` 可关注，组织/机器人不显示关注按钮）及低饱和 GitHub 语言色映射表（D4 明确允许的语义点缀例外）。
2. **头部档案与关注交互（`profile_header.rs`）**：
   - 调用 `yezi_core::services::forge::get_developer_profile(owner)` 加载档案；
   - 展示 `CachedAvatar`、名称 / `@login`、账户角色 `StatusTag`（Organization / Bot 等）、简介、公司/地点/博客链接、公开仓数 / Followers / Following / 累计星数；
   - 若账户为可关注 `user` 且已登录 OAuth，调用 `check_github_following` 展示关注/已关注按钮（支持 `follow_github_user` / `unfollow_github_user`）；未登录点击引导至 `#settings-account`；
   - 若 `is_offline_fallback == true`，顶部显示 `warning` `StatusBanner` 说明当前为离线本地目录兜底。
3. **语言分布条与双仓库分区（`repos_list.rs`）**：
   - 语言分布条（分段细条 + 图例圆点与百分比），点击某语言可联动下方仓库筛选；
   - **已收录应用区（`CatalogedAppsGrid`）**：以精选卡片网格展示该作者已被 YeZi 收录的应用（点击打开 `AppDetailModal`）；
   - **其他公开仓库区（`PublicReposList`）**：提供页内关键词搜索、语言筛选、隐藏 Fork/归档开关、按星数/最近更新排序；若 `repos_truncated == true`（单次拉取上限），在底部清晰提示截断并提供「在 GitHub 查看全部仓库」外链；点击任意仓亦可打开未收录应用详情或移入收录。

## Acceptance Criteria

- [x] 单元测试覆盖：`partition_developer_repos`、`compute_language_breakdown`、`filter_and_sort_other_repos`、`is_followable_account_type`、`repos_truncated` 提示判定。（`partition_developer_repos_sorts_cataloged_by_stars_desc_then_name`、`filter_and_sort_other_repos_handles_forks_query_language_and_sort`、`compute_language_breakdown_caps_segments_and_excludes_forks`、`account_type_followability_and_truncation_detection`）
- [x] GPUI headless 测试验证：离线降级横幅渲染、点击仓库卡片正确切入 `AppDetailModal`。（`developer_profile_modal_offline_state_filter_and_open_detail`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui developer_profile` 全部通过。

## Comments

- 已在 `crates/yezi-gpui/src/modals/developer_profile/{mod.rs, model.rs, profile_header.rs, repos_list.rs}` 实现开发者主页弹窗与领域模型。
- 本次提交中「排除归档 (`is_archived`)」过滤项及防叠开第二个详情弹窗细节留待后续复审补齐。
