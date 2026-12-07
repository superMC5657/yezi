# 05: 悬浮窗几何定高对齐、单应用铺满与 GitHub 关注（个人/组织）

**What to build:** 修复 `--app-zoom` 下开发者主页因 `vh` 导致的纵向撑满屏幕问题及加载骨架屏跳变、修正关闭按钮受 `.modal-header-btn` 覆盖跑偏的问题、优化仅 1 款已收录应用时的卡片排布；并完整实现开发者主页的 GitHub Follow / Unfollow 功能（支持个人 `User` REST 与组织 `Organization` GraphQL，未登录置灰禁用，本人主页隐藏）。

**Status:** resolved

**Blocked by:** 03, 04

## 验收清单

- [x] **悬浮窗尺寸一致性与关闭按钮修正（`src/styles/components-developer-profile.css`、`src/components/DeveloperProfileModal/index.tsx`、`CatalogedAppsGrid.tsx`）**：
  - `.detail-modal.dev-profile-panel` 采用 `width: 100%; max-width: 820px; height: 88%; max-height: 88%;`，消除 `88vh` 在 `.app-window` `zoom` 下的溢出，并保证加载骨架屏与真实页面高度完全一致。
  - `.dev-profile-body` 补齐 `min-height: 0`，滚动严格留在弹窗内部。
  - 关闭按钮移除 `modal-header-btn`（改为 `.modal-close-btn.dev-profile-close`），固定在 `top: 14px; right: 14px;`，头部与错误区右侧留出 `40px` 边距。
  - 加载骨架屏补齐标题/按钮占位、3 项指标条、语言分布条与 5 行列表骨架。
  - `CatalogedAppsGrid` 在仅 1 款已收录应用时附 `.is-single` 单列铺满，消除右侧半行留白。
- [x] **后端组织识别与 GitHub Follow 双通道（`src-tauri/src/github/models.rs`、`models.rs`、`developer_profile.rs`、`oauth/follow.rs`、`oauth/mod.rs`、`commands/oauth.rs`、`lib.rs`）**：
  - `DeveloperProfile` 透传 `is_org`（由 `GitHubUserResponse.user_type` 判定）。
  - 新增 `oauth::follow` 模块，个人账号走 REST `/user/following/{username}`，组织账号（`is_org = true`）走 GraphQL `organization(login) { id viewerIsFollowing }`、`followOrganization`、`unfollowOrganization`。
  - 注册 `check_github_following`、`follow_github_user`、`unfollow_github_user` 三个 camelCase 命令。
- [x] **前端 API、Demo、i18n 与 Follow 交互（`src/App.tsx`、`src/services/api*`、`src/demo/*`、`src/components/DeveloperProfileModal/*`、`src/locales/*.json`）**：
  - `App.tsx` 向 `DeveloperProfileModal` 传入 `oauthUser`。
  - 已登录且非本人主页时展示「关注 / 已关注」按钮，自动同步关注态并在点击切换后实时更新关注者计数；未登录、授权过期或离线降级时按钮 `disabled` 置灰并提示登录后关注，且不发探测请求。
  - 同步补充 `zh-CN.json` / `en-US.json` 词条与 Demo Mock。
- [x] **测试与全量门禁**：
  - `cargo test --manifest-path src-tauri/Cargo.toml follow`（6/6 通过）与 `developer_profile`（8/8 通过）。
  - `pnpm exec tsc --noEmit` 通过。
  - `pnpm vitest run src/components/DeveloperProfileModal src/services/api/ipcArgsNaming.test.ts src/components/countDisplay.test.ts src/components/cssTokens.test.ts src/components/components.i18n.scan.test.ts src/styles/buttons.parity.test.tsx`（7 文件 102 项通过）与 `src/styles/modalLayers.test.ts`（5/5 通过）。

## Comments
- 2026-12-04：根据实际联调反馈与截图核查补齐悬浮窗定高对齐、骨架屏对齐、单应用铺满与个人/组织全覆盖的 GitHub Follow 功能，所有门禁已验证通过。
