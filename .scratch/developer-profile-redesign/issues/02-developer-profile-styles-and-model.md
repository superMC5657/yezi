# 02: 开发者主页视图模型与 Linear 样式体系 (`components-developer-profile.css`)

**What to build:** 抽取纯函数视图模型 `developerProfileModel.ts`（已收录/未收录分区、Fork 过滤、排序、搜索、语言分布聚合与相对时间格式化）并编写完备单元测试；新建 `src/styles/components-developer-profile.css` 并接入 `src/styles/fluent.css`，建立开发者名片顶栏、双列已收录精装卡片、Hairline 分组仓库列表与骨架屏的完整暗亮主题样式。

**Status:** resolved

**Blocked by:** 01

## 验收清单

- [x] **纯函数视图模型（`src/components/DeveloperProfileModal/developerProfileModel.ts`）**：
  - `partitionDeveloperRepos(repos)`：拆分为 `{ cataloged, others }`，`cataloged` 按 `stars` 降序、`name` 升序排列。
  - `filterAndSortOtherRepos(others, { sortBy, query, includeForks })`：默认隐藏 `is_fork === true` 的仓库（开启 `includeForks` 时恢复）；支持按 `name` / `description` / `language` 大小写不敏感检索；支持 `'updated'`（`pushed_at` 倒序，无时间戳排后）与 `'stars'`（`stars` 降序，其次 `pushed_at` 倒序）两种排序。
  - `computeLanguageBreakdown(repos, maxSegments = 5)`：忽略 `is_fork === true` 且无 `language` 的仓库，统计语言占比并合并超出 `maxSegments` 的长尾为 `other` 项；提供克制低饱和的常见编程语言色板（无匹配时回落 `var(--text-tertiary)`）。
  - `computeTotalStars(repos)`：计算非 Fork 仓库的累计星标数，用于头部指标条展示。
  - `formatRelativePushTime(pushedAt, t, nowMs?)`：生成简洁本地化相对时间（今天 / N 天前 / N 个月前 / N 年前）。
- [x] **独立样式表（`src/styles/components-developer-profile.css`）**：
  - 定义名片顶栏 `.dev-profile-header`（含微弱径向氛围光层、`1px solid var(--border-subtle)` 底边、`.dev-profile-hero`、`.dev-profile-meta`、`.dev-stats-bar` `tabular-nums`、`.dev-lang-bar` + `.dev-lang-legend`、`.dev-offline-bar`）。
  - 定义已收录精装双列区 `.dev-cataloged-grid`（`repeat(2, minmax(0, 1fr))`）与 `.dev-cataloged-card`（hover、focus-visible、`[data-theme="dark"]` 内高光与 `.app-card` 同款工艺，卡片主体支持两行简介截断 `.dev-cataloged-desc` 与底栏 `.dev-cataloged-footer`）。
  - 定义其他仓库工具栏 `.dev-repos-toolbar`、搜索输入 `.dev-repos-search`、Fork 开关 `.dev-fork-toggle`、Hairline 分组容器 `.dev-repo-panel` 与行样式 `.dev-repo-row`（`1px solid var(--border-subtle)` 行分割、末行去底边、focus-visible、整行 hover 态）、语言圆点 `.dev-lang-dot` 与加载骨架样式。
  - 定义 `<= 640px` 响应式断点（双列卡片降单列、指标换行、工具栏自然折行无溢出）与 `prefers-reduced-motion` 兼容。
  - 严格只引用 `src/styles/tokens.css` 已定义的 CSS 变量；字重仅用 `400 / 510 / 590`；不使用任何禁用计数类名。
- [x] **样式入口挂载（`src/styles/fluent.css`）**：
  - 在 `@import "./components-launchpad.css";` 之后、`@import "./utilities-a11y.css";` 之前引入 `@import "./components-developer-profile.css";`。
- [x] **测试**：
  - 新增 `src/components/DeveloperProfileModal/developerProfileModel.test.ts`，覆盖分区、Fork 过滤、排序稳定性、搜索过滤、语言分布 Top 5 聚合与 `other` 合并、累计星标与相对时间边界。
  - 运行 `pnpm vitest run src/components/DeveloperProfileModal/developerProfileModel.test.ts src/components/cssTokens.test.ts src/components/countDisplay.test.ts` 全部通过。

## Comments
- 2026-12-04：由 `developer-profile-redesign` Spec 拆出，先沉淀无副作用模型与 CSS 规范再进行组件拆分重构。
- 2026-12-04：已实施 `developerProfileModel.ts` 与 `components-developer-profile.css` 并接入 `fluent.css`；单测与 `cssTokens.test.ts`、`countDisplay.test.ts` 全部通过。
