# 04: 双语 i18n 文案、Demo Mock 数据与组件回归验收

**What to build:** 修复并补全 `zh-CN.json` / `en-US.json` 中 `developer_profile` 命名空间词条，更新 `src/demo/handlers/social.ts` 让在线 Demo 完整呈现开发者主页新布局，并编写 `DeveloperProfileModal` 组件渲染与交互回归测试，最终跑通前后端全量相关检查。

**Status:** resolved

**Blocked by:** 01, 03

## 验收清单

- [x] **双语 i18n 更新（`src/locales/zh-CN.json`、`src/locales/en-US.json`）**：
  - 修复 `"installed"` 歧义词条（或对齐 `InstallActionButton` 统一使用 `app.installed` / `app.get` 等标准键后清理冗余键，确保中英文键集严格对称且不再出现 `"✓ 安装"`）。
  - 补全 `developer_profile` 下新增词条：
    - 头部指标：`stat_repos`、`stat_followers`、`stat_stars`、`offline_notice`、`lang_other`
    - 区块与工具栏：`cataloged_section`、`other_repos_section`、`all_repos_section`、`sort_updated`、`sort_stars`、`search_placeholder`、`clear_search`、`include_forks`、`retry`、`filter_empty_title`、`reset_filters`
    - 行标签与相对时间：`tag_archived`、`tag_fork`、`pushed_today`、`pushed_days_ago`、`pushed_months_ago`、`pushed_years_ago`
  - 严格遵守 `docs/count-display.md`：所有新增文案中**不得包含括号包裹计数**（如 `({{count}})`）。
- [x] **Demo Mock 数据充实（`src/demo/handlers/social.ts`）**：
  - 更新 `handleGetDeveloperProfile`：从 `summaries` 中按 `owner`（大小写不敏感）匹配该开发者的已收录应用投影为富卡片条目（含 `icon`、`icon_bg`、`platforms`、`description`、`is_verified`、`latest_release_tag`）；当某 `login` 无匹配时提供一组代表性示例仓库（包含已收录应用、普通开源仓与 1 个 Fork 仓，含 `language` / `pushed_at` / `license`），保证 Demo 站点也能展示完整层级与工具栏。
- [x] **组件渲染与交互测试（`src/components/DeveloperProfileModal/DeveloperProfileModal.test.tsx`）**：
  - 覆盖头部名片：正常态指标/元信息/语言分布条展示；`is_offline_fallback=true` 时隐藏关注者数并渲染离线提示，不出现 `100` 假数据。
  - 覆盖已收录精装区：展示 `AppIconFrame`、`VerifiedBadge`（区分 `verified` 与 `local`）；验证 `InstallActionButton` 在已纳管（`installed`）、未纳管（`get`）、加载占位（`unknown`）下的状态且**不出现 `"✓ 安装"`**；点击卡片打开详情、点击安装按钮阻止冒泡仅触发安装。
  - 覆盖其他仓库清单：默认隐藏 `is_fork=true` 仓库，勾选「包含 Fork」后显示；验证 `按星标` / `最近更新` 排序切换；验证搜索过滤与「重置筛选」按钮；验证整行点击打开详情、点击 GitHub 外链图标仅调用 `openUrl` 不打开详情。
  - 覆盖错误态：拉取失败显示错误信息，点击「重试」重新请求并成功恢复渲染。
- [x] **全量回归门禁通过**：
  - `cargo test --manifest-path src-tauri/Cargo.toml developer_profile`
  - `pnpm exec tsc --noEmit`
  - `pnpm vitest run src/components/DeveloperProfileModal src/components/countDisplay.test.ts src/components/cssTokens.test.ts src/components/components.i18n.scan.test.ts src/components/badgeConsistency.test.tsx`

## Comments
- 2026-12-04：由 `developer-profile-redesign` Spec 拆出，作为本轮重设计的最终收口与质量门禁。
- 2026-12-04：已完成双语 i18n、Demo Mock、`DeveloperProfileModal.test.tsx` 与门禁验收；8 个测试文件共 101 项 Vitest 用例、`tsc --noEmit` 与 7 项 Rust `developer_profile` 单测全部通过。
