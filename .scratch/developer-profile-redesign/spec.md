# Feature Spec: 开发者主页二级视图视觉与信息架构重设计 (`developer-profile-redesign`)

> 目标范围：`src/components/DeveloperProfileModal/`、`src/styles/components-developer-profile.css`、`src/App.tsx`、`src/services/api/social.ts`、`src/services/api.ts`、`src/types/index.ts`、`src/demo/{tauri-mock.ts,handlers/social.ts}`、`src/locales/{zh-CN,en-US}.json`、`src-tauri/src/github/{mod.rs,models.rs,catalog_service.rs,developer_profile.rs}`、`src-tauri/src/oauth/{mod.rs,follow.rs}`、`src-tauri/src/commands/oauth.rs`、`src-tauri/src/models.rs`、`src-tauri/src/lib.rs` 及配套单元与组件测试。  
> 设计基线：严格遵循 `CONTEXT.md` **D4 Linear 去彩单色界面**、**Fluent 2 矢量图标体系**与 `docs/count-display.md` 数量显示规范。  
> **明确非目标（Out of Scope）**：本 Spec **仅重设计开发者主页二级弹窗视图**（弹窗内提供的 GitHub「关注 / 已关注」操作直连 GitHub 原生账号关注关系），不新增侧栏一级「作者」视图，不新增本地「关注的作者」独立列表/Tab，也不改动搜索栏作者直达入口。

---

## 1. 现状诊断（Root-Cause Analysis）

旧版 `DeveloperProfileModal.tsx` 与 `src-tauri/src/github/developer_profile.rs` 存在以下视觉、信息架构与数据链路问题：

### 1.1 头部视觉单薄、信息重心失衡
1. **右侧大面积留白**：当作者未填写 `bio` / `company` / `location` / `blog` 时，头像右侧仅有名字、`@login`、`GitHub ↗` 与两颗孤立的 `.modal-tag` 灰胶囊（`public_repos`、`followers`），整体显得空洞且缺乏层次。
2. **离线降级伪造数据**：`developer_profile.rs` 在无法拿到 `/users/{dev}` 时硬编码 `followers: 100` 与固定文案，既不真实，也无法让前端区分正常态与离线降级态。
3. **缺少原生关注能力**：浏览到喜欢的独立作者或开源组织时，无法直接在商店弹窗内执行 GitHub Follow 操作。

### 1.2 列表同质化、缺乏商店视角分层
1. **无视觉锚点与重点区分**：已收录应用与普通配置/源码仓混排在同一条线性长列表中，已收录应用缺少 `AppIconFrame` 图标、平台图标与本地化简介。
2. **硬编码配色偏离 D4**：`✓ 已收录` 与 `latest_release_tag` 硬编码了 `--brand-primary` / `--brand-subtle`，未使用标准的 `.status-tag` 与 `VerifiedBadge`，也无法区分 `source=local` 与远端已认证。

### 1.3 交互冗余与文案歧义
1. **「已安装」文案误写**：旧版 `developer_profile.installed` 为 `"✓ 安装"` / `"✓ Install"`，绿色按钮在已纳管状态下却显示“安装”，语义歧义，且未复用 `InstallActionButton`。
2. **重复按钮与不可点击行**：每行重复渲染「查看」按钮，已安装行并排两个功能完全相同的按钮，而整行本身却不可点击。
3. **缺少工具栏与常见信号**：无法按星标/最近更新排序、无法搜索过滤、未默认过滤 Fork；`fork`、`archived`、`pushed_at`、`license` 与 `CatalogItem` 图标/平台字段未透传给前端。

### 1.4 截断与补全缺口
- 单页拉取上限为 `30` 条且未把本地 `collect_by_owner(dev)` 中被分页截断遗漏的已收录应用补并回来。

---

## 2. 设计原则与视觉规范

1. **Linear 面板质感与克制点缀（D4）**：
   - 全弹窗遵循 `tokens.css` 变量体系：字重仅用 `400 / 510 / 590`，圆角使用 `--radius-xs/sm/lg/xl`，缓动使用 `--ease-smooth`，完整兼容 `[data-theme="dark"]` 与亮色模式及 `prefers-reduced-motion`。
   - 顶栏采用极淡的径向微光层（基于头像区向外柔和扩散）与 `1px solid var(--border-subtle)` 底边。
   - **唯一克制的彩色点缀**：头部技术栈分布条与仓库语言圆点使用低饱和 GitHub 语言色映射（无匹配回落 `--text-tertiary`），其余表面、边框、控件保持单色体系。
2. **悬浮子窗口尺寸一致性与 `--app-zoom` 兼容**：
   - `.detail-modal.dev-profile-panel` 使用与广场讨论弹窗同源的百分比定高（`width: 100%; max-width: 820px; height: 88%; max-height: 88%;`），避免使用不随 `.app-window` `zoom: var(--app-zoom, 1)` 缩放的 `vh` 导致面板纵向撑满溢出；固定 `88%` 高度同时保证加载骨架屏与加载完成态拥有完全一致的悬浮窗口外框与零跳变体验。
   - 弹窗主体 `.modal-body.dev-profile-body` 设 `flex: 1 1 auto; min-height: 0; overflow-y: auto;`，确保滚动严格限定在子窗口内部。
   - 右上角关闭按钮使用 `.modal-close-btn.dev-profile-close`（不挂带 `position: relative` 覆盖规则的 `.modal-header-btn`），始终锚定 `top: 14px; right: 14px;`，头部与错误区右侧均预留 `40px` 安全边距。
3. **严格遵守数量显示规范（`docs/count-display.md`）**：
   - 区块标题数字一律使用 `<CountBadge value={n} />`，禁止括号计数、禁止新增视图私有计数类（如 `*-count` / `*-pill`）。
   - **同视图不重复展示同一数字**：头部指标栏展示 `公开仓库`、`关注者`、`获星`（当前拉取非 Fork 仓累计星标）；下方两个列表区块头分别挂 `<CountBadge>` 展示 `已收录应用` 数量与当前筛选后的 `其他公开仓库` 数量。
4. **零额外网络开销**：
   - 已收录应用卡片的图标（`icon`、`icon_bg`）、平台数组（`platforms`）、中英文简介（`description`、`description_en`）、认证/本地来源（`is_verified`、`source`）及协议（`license`）全部由后端从 `CatalogService` 内存合并目录就地投影，不发任何额外 HTTP 请求。
   - `DEVELOPER_REPOS_PAGE_SIZE` 为 `100`（GitHub `/users/{dev}/repos` 单页上限），仅消耗 **1 次** API 请求并复用既有 ETag 304 缓存。
5. **复用全站既有组件契约**：
   - 已收录卡片直接复用 `AppIconFrame`、`VerifiedBadge`（配合 `resolveVerifiedBadgeVariant`）、`PlatformIcon`、`InstallActionButton` 与 `.status-tag`；工具栏排序复用 `SegmentedControl`（`size="compact"`）；头像复用 `CachedAvatar`；外框复用 `ModalShell`。

---

## 3. 信息架构与布局蓝图

```text
┌─────────────────────────────────────────────────────────────────────────────┐
│  [径向微光顶栏 · 88% 悬浮窗口]                                           ✕  │
│  ┌────────┐  Huzi  @superMC5657                  [ 关注 ]  [ GitHub ↗ ]     │
│  │  72px  │  一句话简介 / 公司 · 地区 · 个人网站                             │
│  │ 头像框 │                                                                 │
│  └────────┘  72 公开仓库  |  10 关注者  |  5 获星                            │
│              [━━━━━━ Rust 55% ━━━━━━][━━ Go 20% ━━][━ JS 15% ━][其他]       │
├─────────────────────────────────────────────────────────────────────────────┤
│  已收录应用  2                                                              │
│  ┌──────────────────────────────────┐  ┌──────────────────────────────────┐ │
│  │ [36] yezi ✓       v0.2.1         │  │ [36] jbgit ✓      v0.2.2         │ │
│  │      轻量级跨平台开源应用商店...   │  │      JetBrains 风格终端 Git...   │ │
│  │      ⊞  🐧 · ★ 2 · ● Rust [获取]│  │      ⊞  🐧 · ★ 1 · ● Rust [已安装]│ │
│  └──────────────────────────────────┘  └──────────────────────────────────┘ │
├─────────────────────────────────────────────────────────────────────────────┤
│  其他公开仓库  28 · 展示最近 100 个   [最近更新 | 按星标] [🔍 筛选] [□ 含Fork]│
│  ┌────────────────────────────────────────────────────────────────────────┐ │
│  │ yezi-launchpad                                      2 天前 · ● JS  ↗   │ │
│  │ Static Launchpad manifest and zero-backend launch automation...        │ │
│  │ ★ 0   ⑂ 0   MIT                                                        │ │
│  ├────────────────────────────────────────────────────────────────────────┤ │
│  │ z-reader                                            5 天前 · ● Rust ↗  │ │
│  │ 现代桌面 RSS 阅读器 - Rust + Tauri 2 + Vue 3                           │ │
│  │ ★ 1   ⑂ 0   Apache-2.0                                                 │ │
│  └────────────────────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────────────────────┘
```

### Zone 1 · 开发者名片顶栏（`ProfileHeader`）
- **左侧头像**：`CachedAvatar`（`size={72}`），配外层柔和描边与微阴影；右上角固定 `.modal-close-btn.dev-profile-close`（`X`，`aria-label={t('developer_profile.close')}`）。
- **主身份行与操作簇**：展示 `profile.name || profile.login`（字重 `590`）+ `@login`（次级色），右侧 `.dev-profile-actions` 并排放置 **GitHub Follow 按钮**与紧凑 `GitHub ↗` 次级按钮（`btn-fluent btn-secondary btn-compact`）：
  - **展示范围**：对所有外部账号（个人 `User` 与组织 `Organization`）均展示 Follow 按钮；仅当查看当前已登录用户本人主页（`isSelf`，大小写不敏感匹配）时隐藏。
  - **已登录且在线（`oauthUser && !oauthUser.is_expired && !profile.is_offline_fallback`）**：打开档案后自动探测当前账号是否已关注该开发者/组织；未关注时渲染主按钮态（`btn-primary` + `UserPlus` +「关注」），已关注时渲染次级激活态（`btn-secondary` + `UserCheck` +「已关注」+ `aria-pressed="true"`）；点击立即切换关注/取消关注，并按 `+1 / -1` 实时更新指标条中的关注者计数（下限夹紧为 `0`）。探测或请求失败时就地显示 `.dev-follow-error` 提示。
  - **未登录 / 授权过期 / 离线降级**：渲染次级按钮态并强制置灰禁用（`disabled`，不发起关注状态探测），悬停提示「请先登录 GitHub 后再关注」。
- **个人简介与元信息**：`bio`（最多 2 行自然换行）；`company`、`location`、`blog` 以紧凑内联元信息行呈现（图标 `12px` + 文本），`blog` 支持点击打开外链并规范化 `https://` 前缀。
- **结构化指标条（`.dev-stats-bar`）**：
  - 在线态：显示 `公开仓库`（`profile.public_repos`）、`关注者`（`Math.max(0, profile.followers + followerDelta)`），以及当非 Fork 仓库累计星标 `> 0` 时显示 `获星`；数值使用大号 `tabular-nums`（字重 `590`）。
  - 离线降级态（`profile.is_offline_fallback === true`）：隐藏关注者数，显示已知 `公开仓库` 计数，并在指标条下方展示一行紧凑的 `.dev-offline-bar`（`WifiOff` 图标 + “离线或请求受限，当前仅展示本地已收录应用”）。
- **技术栈语言分布条（`.dev-lang-bar` + `.dev-lang-legend`）**：
  - 统计非 Fork 仓库的 `language` 分布，仅当至少存在 1 个带语言的仓库时渲染；
  - `4px` 高圆角分段条，最多显示前 5 种主语言，剩余合并为“其他”（使用 `--border-highlight`），下方附紧凑单行图例。

### Zone 2 · 已收录应用精装区（`CatalogedAppsGrid`）
- 仅当 `cataloged.length > 0` 时渲染（独立于下方筛选框，保证作者的核心应用始终醒目展示）。
- 区块标题：`Package` 图标 + `已收录应用` + `<CountBadge value={cataloged.length} />`。
- **自适应单/双列卡片网格（`.dev-cataloged-grid`）**：仅 1 款已收录应用时附 `.is-single` 以单列全宽平衡铺展，2 款及以上采用桌面端双列 `repeat(2, minmax(0, 1fr))`（`gap: 10px`），`<= 640px` 自动降为单列。
- **单张卡片（`.dev-cataloged-card`）**：
  - 整卡可点击（鼠标点击 + 键盘 `Enter` / `Space`）打开详情。
  - **顶行**：`AppIconFrame`（`size="md"`，`36×36`）+ 应用名（单行省略）+ `VerifiedBadge`（`resolveVerifiedBadgeVariant`：`verified` 蓝标 / `local` 本地橘黄标）+ 版本号（`.status-tag` 等宽）。
  - **中行**：2 行截断简介（通过 `cardDescription` 按界面语言优先 `description_en` / `description`）。
  - **底栏**：左侧显示最多 4 个 `PlatformIcon` + 星标数（`★ N`）+ 语言圆点（如有）；右侧直接复用 `InstallActionButton`。

### Zone 3 · 其他公开仓库清单（`PublicReposList`）
- **区块头与工具栏**：
  - 标题行：存在已收录应用时为「其他公开仓库」，否则为「公开仓库」，后接 `<CountBadge value={visibleRepos.length} />`；`profile.repos_truncated` 为 `true` 时显示叙述提示 `展示最近 {{count}} 个`（无括号计数）。
  - 工具栏（`.dev-repos-toolbar`，当 `others.length > 0` 时渲染）：`SegmentedControl`（`size="compact"`）切换 `最近更新`（默认）与 `按星标`；`others.length >= 6` 时显示过滤框（带清空按钮）；存在 `is_fork === true` 仓库时显示「包含 Fork」开关（默认关闭）。
- **Hairline 分组列表（`.dev-repo-panel`）**：
  - 单一外框容器 + `1px solid var(--border-subtle)` 行分割；整行可点击（含键盘 `Enter` / `Space`）进入 `AppDetailModal`；
  - 首行：仓库名 + 可选 `.status-tag`（`已归档` / `Fork`）；次行：单行截断简介；元信息行：语言圆点 + 语言名、星标 `★`、Fork 数、开源协议、`pushed_at` 相对时间；右端仅保留 `ExternalLink` 图标按钮（阻止冒泡，直开 GitHub）。
- **筛选空态**：当因搜索或隐藏 Fork 导致结果为空时，展示轻量空态提示与「重置筛选」按钮。

### 加载骨架屏与错误态
- **骨架屏（Loading Skeleton）**：头部与主体骨架分别对齐 `ProfileHeader`（72px 头像 + 标题与按钮行 + bio + 3 项指标 + 语言分布条）和主体区（双列卡片 + 工具栏 + 5 行仓库列表），固定填充在 `88%` 悬浮容器内，消除加载完成瞬间尺寸跳变。
- **错误态（Error State）**：展示清晰错误信息与「重试」按钮（左侧预留 `40px` 右边距避让关闭按钮），点击重新发起 `getDeveloperProfile` 请求。

---

## 4. 数据契约与后端补强

### 4.1 Rust 模型扩展（`src-tauri/src/models.rs`）
所有新增字段均带 `#[serde(default)]`（及可选字段 `skip_serializing_if`），保持向后兼容：
- `DeveloperProfile` 新增：
  - `#[serde(default)] pub is_offline_fallback: bool`
  - `#[serde(default)] pub is_org: bool`
- `DeveloperRepoItem` 新增：
  - `#[serde(default)] pub is_fork: bool`
  - `#[serde(default)] pub is_archived: bool`
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub pushed_at: Option<String>`
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub license: Option<String>`
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub icon: Option<String>`
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub icon_bg: Option<String>`
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub description_en: Option<String>`
  - `#[serde(default, skip_serializing_if = "Vec::is_empty")] pub platforms: Vec<String>`
  - `#[serde(default)] pub is_verified: bool`
  - `#[serde(default, skip_serializing_if = "Option::is_none")] pub source: Option<String>`

### 4.2 GitHub 抓取与目录融合（`src-tauri/src/github/mod.rs`、`models.rs`、`catalog_service.rs`、`developer_profile.rs`）
1. `DEVELOPER_REPOS_PAGE_SIZE = 100`。
2. `GitHubUserResponse` 补充 `#[serde(rename = "type", default)] pub user_type: Option<String>`；`GitHubRepoResponse` 补充 `#[serde(default)] pub archived: Option<bool>`。
3. 远端仓库命中 `CatalogService` 合并目录（通过 `CatalogStore::get_with_origin` 同时覆盖远端精选与本地自维护 `source = "local"`）时，回填 `icon`、`icon_bg`、`description`、`description_en`、`platforms`、`license`、`is_verified`、`source`。
4. 远端映射完成后，遍历 `collect_by_owner(dev)` 将缺失的已收录仓库补并进 `repos`（按 `canonical_app_id` 去重）。
5. 离线/限流降级设 `followers = 0`、`bio = None`、`is_offline_fallback = true`、`is_org = false`、`repos_truncated = false`。
6. 在线态 `repos_truncated` 以 `effective_public_repos > remote_fetched_count` 判定。

### 4.3 GitHub Follow 命令与双通道接口（`src-tauri/src/oauth/follow.rs`、`commands/oauth.rs`）
- 复用 OAuth Device Flow 已有 `OAUTH_SCOPE = "public_repo user"`（`user` scope 已涵盖 `user:follow` 权限）。
- 提供 3 个 camelCase 命令：`check_github_following(username, isOrg?)`、`follow_github_user(username, isOrg?)`、`unfollow_github_user(username, isOrg?)`：
  - **个人账号（`is_org != true`）**：走 GitHub REST `/user/following/{username}`（`GET` 判 204/404、`PUT` 关注、`DELETE` 取消关注）。
  - **组织账号（`is_org == true`）**：走 GitHub GraphQL `/graphql`（`organization(login) { id viewerIsFollowing }` 查询节点 ID 与关注状态，`followOrganization` / `unfollowOrganization` mutation 变更关注状态）。
- 所有入参经 `validate_github_username` 校验与 percent-encoding，非法用户名在发网前即拦截；401/403 经 `oauth::map_auth_status` 统一映射为可操作错误文案。

### 4.4 TypeScript 类型与 Demo Mock
- `src/types/index.ts` 同步扩展 `DeveloperProfile`（含 `is_offline_fallback`、`is_org`）与导出 `DeveloperRepoItem`。
- `src/services/api.ts` 与 `src/services/api/social.ts` 注册并封装 `checkGithubFollowing`、`followGithubUser`、`unfollowGithubUser`。
- `src/demo/handlers/social.ts` 与 `src/demo/tauri-mock.ts` 补齐富卡开发者档案与 Follow 只读降级 mock。

---

## 5. 响应式、无障碍与质量门禁

1. **响应式**：`<= 640px` 头部改竖向紧凑排布、指标条允许换行、双列卡片降为单列、工具栏控件自然折行且无横向滚动条。
2. **键盘与无障碍**：
   - 弹窗面板聚焦与 ESC 关闭由 `ModalShell` 统一保障；
   - 可点击卡片/行具备 `role="button"`、`tabIndex={0}` 与 `Enter` / `Space` 键盘激活；内部 `InstallActionButton` 与外链按钮均调用 `e.stopPropagation()`；
   - Follow 按钮在已关注态带 `aria-pressed="true"`，置灰态具备明确 `title` 提示。
3. **测试与静态门禁**：
   - `cargo test --manifest-path src-tauri/Cargo.toml developer_profile`
   - `cargo test --manifest-path src-tauri/Cargo.toml follow`
   - `pnpm exec tsc --noEmit`
   - `pnpm vitest run src/components/DeveloperProfileModal src/services/api/ipcArgsNaming.test.ts src/components/countDisplay.test.ts src/components/cssTokens.test.ts src/components/components.i18n.scan.test.ts src/components/badgeConsistency.test.tsx src/styles/tokens.parity.test.ts src/styles/buttons.parity.test.tsx src/styles/modalLayers.test.ts`

---

## 6. 实施 Issue 清单

1. `01-backend-profile-enrichment-and-merge.md`: 后端开发者仓库元数据扩充、目录合并去重、`per_page=100`、离线降级修复与 TS 类型同步
2. `02-developer-profile-styles-and-model.md`: 纯逻辑视图模型（分区、筛选、排序、语言分布、相对时间）与 `components-developer-profile.css` 样式体系
3. `03-developer-profile-modal-redesign.md`: `DeveloperProfileModal` 模块化重构（名片顶栏、双列已收录精装区、Hairline 仓库列表、骨架屏与重试）
4. `04-i18n-demo-and-regression-tests.md`: 双语文案补全与修复、Demo Mock 更新、组件渲染测试与全量门禁验收
5. `05-github-follow-and-modal-polish.md`: 悬浮窗定高与关闭按钮修复、单应用铺满优化、GitHub 个人/组织双通道 Follow 功能与回归测试
