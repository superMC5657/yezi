# 03: `DeveloperProfileModal` 模块化重构与三段式界面落地

**What to build:** 将平铺的 `src/components/DeveloperProfileModal.tsx` 重构为 `src/components/DeveloperProfileModal/` 目录模块（`index.tsx`、`ProfileHeader.tsx`、`CatalogedAppsGrid.tsx`、`PublicReposList.tsx`），实现开发者名片顶栏、双列已收录精装卡片区、可排序过滤的 Hairline 仓库清单、结构化骨架屏与错误重试态，彻底替换内联样式与歧义按钮。

**Status:** resolved

**Blocked by:** 01, 02

## 验收清单

- [x] **模块结构整理（`src/components/DeveloperProfileModal/index.tsx`）**：
  - 删除旧单文件 `src/components/DeveloperProfileModal.tsx`，新建 `src/components/DeveloperProfileModal/index.tsx`，保持同名导出 `DeveloperProfileModal` 与完全兼容的 Props 签名（`src/App.tsx` 懒加载路径 `./components/DeveloperProfileModal` 无缝解析）。
  - 在内部管理拉取态（支持通过 `retryNonce` 触发手动重试）、排序（`updated` | `stars`，默认 `updated`）、筛选词与 `includeForks`（默认 `false`），每次切换 `developer` 或关闭重开时重置筛选状态并取消过期请求。
  - 加载态渲染匹配新布局的骨架屏（头像 + 指标条 + 语言条 + 双列卡片骨架 + 列表行骨架）；错误态显示清晰提示与「重试」按钮。
- [x] **Zone 1 · 开发者名片顶栏（`src/components/DeveloperProfileModal/ProfileHeader.tsx`）**：
  - 渲染 `CachedAvatar`（`size={72}`）、姓名 / `@login`、右上 `GitHub ↗` 次级按钮。
  - 渲染 `bio` 与紧凑元信息行（`company`、`location`、`blog`，外链走 `tauriApi.openUrl` 且规范化 `https://` 前缀）。
  - 渲染 `.dev-stats-bar`（`公开仓库`、`关注者`、非零时显示 `获星`）；当 `profile.is_offline_fallback` 为真时隐藏关注者数并渲染 `.dev-offline-bar` 降级提示。
  - 基于 `computeLanguageBreakdown(profile.repos)` 渲染 4px 技术栈语言条与图例。
- [x] **Zone 2 · 已收录应用精装区（`src/components/DeveloperProfileModal/CatalogedAppsGrid.tsx`）**：
  - 仅当 `cataloged.length > 0` 时渲染，标题挂 `<CountBadge value={cataloged.length} />`。
  - 桌面端双列卡片网格，每张卡片整卡可点击（鼠标点击 + 键盘 `Enter`/`Space`）并关闭当前弹窗直达应用详情；内部操作按钮阻止冒泡。
  - 复用 `AppIconFrame`（`size="md"`）、`VerifiedBadge`（`resolveVerifiedBadgeVariant` 自动区分 `verified` 与 `local`）、`.status-tag` 版本号、按语言环境优先 `description_en` / `description` 的 2 行截断简介、`PlatformIcon` 列表、星标/语言元信息。
  - 主操作按钮直接复用 `InstallActionButton`（传入 `onOpenDetail`、`onQuickInstall` 与 `isInstalled` / `isManaged` / `isInstalling` 状态），彻底消除旧版 `"✓ 安装"` 文案与冗余「查看」按钮。
- [x] **Zone 3 · 其他公开仓库清单（`src/components/DeveloperProfileModal/PublicReposList.tsx`）**：
  - 标题按是否存在已收录应用切换「其他公开仓库」/「公开仓库」并挂 `<CountBadge value={filteredOthers.length} />`；`profile.repos_truncated` 为真时显示 `展示最近 {{count}} 个` 叙述提示。
  - 工具栏包含：`SegmentedControl`（`size="compact"`）切换 `最近更新` / `按星标`；当 `others.length >= 6` 时展示搜索过滤框（带清空按钮）；当 `others` 含 Fork 仓库时展示「包含 Fork」轻量开关。
  - `.dev-repo-panel` 内每行整行可点击进详情（键盘可达）；行内展示仓库名、`.status-tag`（`Archived` / `Fork`）、单行截断简介、语言圆点 + 语言名、星标、Fork 数、协议、`pushed_at` 相对时间；行右端仅保留 `ExternalLink` 图标按钮（阻止冒泡直开 GitHub）。
  - 当筛选后为空时渲染轻量空态与「重置筛选」按钮。
- [x] **静态门禁与类型检查**：
  - 遵循 `docs/count-display.md`（无括号计数、无私有计数类）与 `src/components/cssTokens.test.ts`（无未定义 CSS 变量）。
  - 运行 `pnpm exec tsc --noEmit` 与 `pnpm vitest run src/components/cssTokens.test.ts src/components/countDisplay.test.ts` 通过。

## Comments
- 2026-12-04：由 `developer-profile-redesign` Spec 拆出，对齐 `AppDetailModal/` 目录组织习惯。
- 2026-12-04：已完成 `DeveloperProfileModal/` 模块化拆分与三段式视图实现，并同步更新 `buttons.parity.test.tsx` 紧凑按钮数量预期；`tsc --noEmit` 与门禁测试全通过。
